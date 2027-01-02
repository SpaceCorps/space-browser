//! Bounded JSON-RPC/MCP stdio entry point. The launching operator, not the client, authorizes files.
use serde::de::{self, Deserialize, MapAccess, SeqAccess, Visitor};
use serde_json::{Value, json};
use space_browser::layout::Viewport;
use space_browser_agent_control::{PAGE_CAP, Scopes, Session};
use std::{
    collections::BTreeMap,
    fmt,
    fs::File,
    io::{self, BufRead, Read, Write},
};
const VERSION: &str = "2026-07-28";
const LEGACY: &str = "2025-11-25";
const REQUEST_CAP: usize = 64 * 1024;
const RESPONSE_CAP: usize = 512 * 1024;
// Reject duplicate keys recursively rather than accepting last-value-wins ambiguity.
struct Unique(Value);
impl<'de> Deserialize<'de> for Unique {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        d.deserialize_any(UniVisitor)
    }
}
struct UniVisitor;
impl<'de> Visitor<'de> for UniVisitor {
    type Value = Unique;
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a JSON value without duplicate keys")
    }
    fn visit_bool<E: de::Error>(self, v: bool) -> Result<Unique, E> {
        Ok(Unique(json!(v)))
    }
    fn visit_i64<E: de::Error>(self, v: i64) -> Result<Unique, E> {
        Ok(Unique(json!(v)))
    }
    fn visit_u64<E: de::Error>(self, v: u64) -> Result<Unique, E> {
        Ok(Unique(json!(v)))
    }
    fn visit_f64<E: de::Error>(self, v: f64) -> Result<Unique, E> {
        Ok(Unique(json!(v)))
    }
    fn visit_str<E: de::Error>(self, v: &str) -> Result<Unique, E> {
        Ok(Unique(json!(v)))
    }
    fn visit_string<E: de::Error>(self, v: String) -> Result<Unique, E> {
        Ok(Unique(Value::String(v)))
    }
    fn visit_none<E: de::Error>(self) -> Result<Unique, E> {
        Ok(Unique(Value::Null))
    }
    fn visit_unit<E: de::Error>(self) -> Result<Unique, E> {
        Ok(Unique(Value::Null))
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut a: A) -> Result<Unique, A::Error> {
        let mut values = Vec::new();
        while let Some(v) = a.next_element::<Unique>()? {
            values.push(v.0);
        }
        Ok(Unique(Value::Array(values)))
    }
    fn visit_map<A: MapAccess<'de>>(self, mut a: A) -> Result<Unique, A::Error> {
        let mut obj = serde_json::Map::new();
        while let Some((k, v)) = a.next_entry::<String, Unique>()? {
            if obj.insert(k, v.0).is_some() {
                return Err(de::Error::custom("duplicate key"));
            }
        }
        Ok(Unique(Value::Object(obj)))
    }
}
fn read_line(r: &mut impl BufRead, buf: &mut Vec<u8>) -> io::Result<Option<bool>> {
    buf.clear();
    let mut oversized = false;
    let mut got = false;
    loop {
        let available = r.fill_buf()?;
        if available.is_empty() {
            return Ok(got.then_some(!oversized));
        }
        got = true;
        let n = available
            .iter()
            .position(|b| *b == b'\n')
            .map_or(available.len(), |i| i + 1);
        let done = available[n - 1] == b'\n';
        if !oversized {
            if buf.len() + n > REQUEST_CAP {
                oversized = true;
                buf.clear();
            } else {
                buf.extend_from_slice(&available[..n]);
            }
        }
        r.consume(n);
        if done {
            return Ok(Some(!oversized));
        }
    }
}
fn error(id: Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}
fn result(id: Value, value: Value) -> Value {
    json!({"jsonrpc":"2.0","id":id,"result":value})
}
fn supported_error(id: Value, requested: &str) -> Value {
    let mut v = error(id, -32022, "Unsupported protocol version");
    v["error"]["data"] = json!({"supported":[VERSION,LEGACY],"requested":requested});
    v
}
fn server_info() -> Value {
    json!({"name":"space-browser-agent-control","version":env!("CARGO_PKG_VERSION")})
}
struct Protocol {
    legacy: bool,
    initialized: bool,
}
impl Protocol {
    fn handle(&mut self, session: &mut Session, v: Value) -> Option<Value> {
        let id = v.get("id").cloned().unwrap_or(Value::Null);
        let valid_id = id.as_str().is_some_and(|s| s.len() <= 128)
            || id.as_i64().is_some()
            || id.as_u64().is_some();
        let Some(method) = v
            .get("method")
            .and_then(Value::as_str)
            .filter(|m| m.len() <= 128)
        else {
            return Some(error(Value::Null, -32600, "Invalid Request"));
        };
        if v.get("jsonrpc").and_then(Value::as_str) != Some("2.0") || !v.is_object() {
            return Some(error(Value::Null, -32600, "Invalid Request"));
        }
        if v.get("id").is_none() {
            if self.legacy && method == "notifications/initialized" {
                self.initialized = true;
            }
            return None;
        }
        if !valid_id {
            return Some(error(Value::Null, -32600, "Invalid Request id"));
        }
        let empty = json!({});
        let params = v.get("params").unwrap_or(&empty);
        if !params.is_object() {
            return Some(error(id, -32602, "Invalid params"));
        }
        if method == "initialize" {
            if self.legacy {
                return Some(error(id, -32600, "Already initialized"));
            }
            let requested = params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or("");
            if requested != LEGACY {
                return Some(supported_error(id, requested));
            }
            self.legacy = true;
            return Some(result(
                id,
                json!({"protocolVersion":LEGACY,"capabilities":{"tools":{}},"serverInfo":server_info(),"instructions":"Local approved files only; browse with explicit context and authorized scopes."}),
            ));
        }
        let meta = params.get("_meta");
        let version = meta
            .and_then(|m| m.get("io.modelcontextprotocol/protocolVersion"))
            .and_then(Value::as_str);
        let modern = version.is_some() || method == "server/discover";
        if let Some(version) = version
            && version != VERSION
        {
            return Some(supported_error(id, version));
        }
        if method == "server/discover" {
            return Some(result(
                id,
                json!({"resultType":"complete","supportedVersions":[VERSION,LEGACY],"capabilities":{"tools":{}},"serverInfo":server_info(),"instructions":"Local approved files only, exact context and scopes required; no network or script.","ttlMs":0,"cacheScope":"private"}),
            ));
        }
        if modern {
            if !meta
                .and_then(|m| m.get("io.modelcontextprotocol/clientCapabilities"))
                .is_some_and(Value::is_object)
            {
                return Some(error(id, -32602, "Missing client capabilities metadata"));
            }
        } else if !self.legacy || !self.initialized {
            return Some(error(
                id,
                -32602,
                "Missing protocol metadata or legacy initialization",
            ));
        }
        let mut res = match method {
            "ping" if !modern => json!({}),
            "tools/list" => {
                if params.get("cursor").is_some() {
                    return Some(error(id, -32602, "No pagination cursor"));
                }
                let mut r = json!({"tools":session.tools()});
                if modern {
                    r["ttlMs"] = json!(0);
                    r["cacheScope"] = json!("private");
                }
                r
            }
            "tools/call" => {
                let Some(name) = params.get("name").and_then(Value::as_str) else {
                    return Some(error(id, -32602, "Missing tool name"));
                };
                let args = params.get("arguments").unwrap_or(&empty);
                match session.call(name, args) {
                    Ok(value) => {
                        let text = serde_json::to_string(&value).ok()?;
                        json!({"content":[{"type":"text","text":text}],"structuredContent":value,"isError":false})
                    }
                    Err(reason) => {
                        json!({"content":[{"type":"text","text":reason}],"isError":true})
                    }
                }
            }
            _ => return Some(error(id, -32601, "Method not supported")),
        };
        if modern {
            res["resultType"] = json!("complete");
        }
        Some(result(id, res))
    }
}
fn run() -> Result<(), &'static str> {
    let mut pages = BTreeMap::new();
    let mut start = None;
    let mut scopes = Scopes::default();
    let mut fixtures = Vec::new();
    let mut semantic_tree = false;
    let mut view = Viewport {
        width: 800,
        height: 600,
    };
    let mut args = std::env::args().skip(1);
    let mut total = 0usize;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--page" => {
                let value = args.next().ok_or("missing page ID/path")?;
                let (id, path) = value.split_once('=').ok_or("expected PAGE=FILE")?;
                if pages.len() >= 8
                    || pages.contains_key(id)
                    || id.is_empty()
                    || id.len() > 48
                    || !id
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
                {
                    return Err("invalid approved page ID or count");
                }
                let file = File::open(path).map_err(|_| "could not open approved page")?;
                if !file
                    .metadata()
                    .map_err(|_| "page metadata failed")?
                    .is_file()
                {
                    return Err("approved page must be a regular file");
                }
                let mut data = Vec::new();
                file.take((PAGE_CAP + 1) as u64)
                    .read_to_end(&mut data)
                    .map_err(|_| "approved page read failed")?;
                total = total.saturating_add(data.len());
                if data.len() > PAGE_CAP || total > 8 * 1024 * 1024 {
                    return Err("approved page size limit");
                }
                pages.insert(id.into(), data);
            }
            "--start" => {
                if start.is_some() {
                    return Err("duplicate start page");
                }
                start = Some(args.next().ok_or("missing start page")?);
            }
            "--viewport" => {
                let str = args.next().ok_or("missing viewport")?;
                let (w, h) = str.split_once('x').ok_or("expected WIDTHxHEIGHT")?;
                view = Viewport {
                    width: w.parse().map_err(|_| "invalid viewport")?,
                    height: h.parse().map_err(|_| "invalid viewport")?,
                };
            }
            "--allow-scroll" => scopes.scroll = true,
            "--allow-viewport" => scopes.viewport = true,
            "--allow-navigation" => scopes.navigate = true,
            "--allow-semantic-tree" => semantic_tree = true,
            "--webmcp-fixture" => {
                if fixtures.len() >= 8 {
                    return Err("fixture limit");
                }
                fixtures.push(args.next().ok_or("fixture page ID required")?);
            }
            _ => {
                return Err(
                    "usage: space-browser-agent-control --page ID=FILE --start ID [--viewport WIDTHxHEIGHT] [--allow-scroll] [--allow-viewport] [--allow-navigation] [--allow-semantic-tree] [--webmcp-fixture PAGE]",
                );
            }
        }
    }
    let mut session = Session::new(
        pages,
        start.as_deref().ok_or("--start required")?,
        view,
        scopes,
    )?;
    if semantic_tree {
        session.enable_semantic_tree();
    }
    for page in fixtures {
        session.enable_webmcp_fixture(&page, "Local fixture note".into())?;
    }
    let mut protocol = Protocol {
        legacy: false,
        initialized: false,
    };
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    let mut bytes = Vec::with_capacity(4096);
    while let Some(valid) = read_line(&mut input, &mut bytes).map_err(|_| "stdio input failed")? {
        let response = if !valid {
            Some(error(Value::Null, -32700, "Request line exceeds limit"))
        } else {
            match serde_json::from_slice::<Unique>(&bytes) {
                Ok(v) => protocol.handle(&mut session, v.0),
                Err(_) => Some(error(Value::Null, -32700, "Invalid JSON or duplicate keys")),
            }
        };
        if let Some(mut response) = response {
            let mut encoded =
                serde_json::to_vec(&response).map_err(|_| "response serialization failed")?;
            if encoded.len() > RESPONSE_CAP {
                response = error(
                    response.get("id").cloned().unwrap_or(Value::Null),
                    -32603,
                    "Response exceeds limit",
                );
                encoded =
                    serde_json::to_vec(&response).map_err(|_| "response serialization failed")?;
            }
            output
                .write_all(&encoded)
                .and_then(|_| output.write_all(b"\n"))
                .and_then(|_| output.flush())
                .map_err(|_| "stdio output failed")?;
        }
    }
    Ok(())
}
fn main() {
    if let Err(err) = run() {
        eprintln!("space-browser-agent-control: {err}");
        std::process::exit(1);
    }
}
