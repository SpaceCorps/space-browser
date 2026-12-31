use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Write},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
};
struct Pipe {
    child: Child,
    input: Option<ChildStdin>,
    output: BufReader<ChildStdout>,
    id: u32,
}
impl Pipe {
    fn new(writes: bool) -> Self {
        Self::with_fixture(writes, false)
    }
    fn with_fixture(writes: bool, fixture_tools: bool) -> Self {
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures");
        let mut command = Command::new(env!("CARGO_BIN_EXE_space-browser-agent-control"));
        command
            .arg("--page")
            .arg(format!("first={}", fixture.join("first.html").display()))
            .arg("--page")
            .arg(format!("second={}", fixture.join("second.html").display()))
            .args(["--start", "first", "--viewport", "160x90"]);
        if writes {
            command.args(["--allow-scroll", "--allow-viewport", "--allow-navigation"]);
        }
        if fixture_tools {
            command.args(["--webmcp-fixture", "first"]);
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let input = child.stdin.take();
        let output = BufReader::new(child.stdout.take().unwrap());
        Self {
            child,
            input,
            output,
            id: 1,
        }
    }
    fn raw(&mut self, bytes: &[u8]) -> Value {
        let input = self.input.as_mut().unwrap();
        input.write_all(bytes).unwrap();
        input.write_all(b"\n").unwrap();
        input.flush().unwrap();
        let mut line = String::new();
        assert_ne!(self.output.read_line(&mut line).unwrap(), 0);
        serde_json::from_str(&line).unwrap()
    }
    fn rpc(&mut self, method: &str, mut params: Value) -> Value {
        params["_meta"] = json!({"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}});
        let req = json!({"jsonrpc":"2.0","id":self.id,"method":method,"params":params});
        self.id += 1;
        self.raw(&serde_json::to_vec(&req).unwrap())
    }
    fn call(&mut self, name: &str, args: Value) -> Value {
        self.rpc("tools/call", json!({"name":name,"arguments":args}))["result"].clone()
    }
    fn info(&mut self) -> Value {
        self.call("browser.session", json!({}))["structuredContent"].clone()
    }
}
impl Drop for Pipe {
    fn drop(&mut self) {
        drop(self.input.take());
        let _ = self.child.wait();
    }
}
#[test]
fn actual_entry_point_inspects_dom_and_paint_without_hidden_content() {
    let mut p = Pipe::new(false);
    let discover = p.raw(br#"{"jsonrpc":"2.0","id":1,"method":"server/discover"}"#);
    assert_eq!(discover["result"]["supportedVersions"][0], "2026-07-28");
    let tools = p.rpc("tools/list", json!({}));
    assert!(!tools.to_string().contains("browser.navigate"));
    let info = p.info();
    let c = info["context"].clone();
    assert_eq!(c["origin"], "local:first");
    let tree = p.call(
        "browser.dom_tree",
        json!({"context":c,"start":0,"limit":100}),
    );
    assert!(tree.to_string().contains("section"));
    assert!(!tree.to_string().contains("SECRET"));
    let matches = p.call(
        "browser.query_selector",
        json!({"context":c,"selector":"section > .target","limit":8}),
    );
    assert_eq!(
        matches["structuredContent"]["ids"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let bad = p.call(
        "browser.query_selector",
        json!({"context":c,"selector":"input[value=SECRET]","limit":8}),
    );
    assert_eq!(bad["isError"], true);
    let visible = p.call(
        "browser.visible_text",
        json!({"context":c,"offset":0,"limit":100}),
    );
    assert!(visible.to_string().contains("Visible test"));
    assert!(!visible.to_string().contains("SECRET"));
    let svg = p.call("browser.svg_preview", json!({"context":c}));
    assert!(
        svg["structuredContent"]["svg"]
            .as_str()
            .unwrap()
            .starts_with("<svg")
    );
    assert!(!svg.to_string().contains("SECRET"));
    let view = p.call("browser.viewport", json!({"context":c}));
    assert_eq!(view["structuredContent"]["viewport"]["width"], 160);
    assert_eq!(
        p.call("browser.navigate", json!({"context":c,"page":"second"}))["isError"],
        true
    );
}
#[test]
fn real_mutations_mint_context_and_reject_stale_operations() {
    let mut p = Pipe::new(true);
    let c = p.info()["context"].clone();
    let sc = p.call("browser.scroll", json!({"context":c,"x":0,"y":100}));
    assert_eq!(sc["isError"], false);
    let next = sc["structuredContent"]["context"].clone();
    assert_ne!(next, c);
    assert_eq!(
        p.call("browser.viewport", json!({"context":c}))["isError"],
        true
    );
    let hit = p.call("browser.hit_test", json!({"context":next,"x":1,"y":1}));
    assert_eq!(hit["isError"], false);
    let view = p.call(
        "browser.set_viewport",
        json!({"context":next,"width":320,"height":180}),
    );
    assert_eq!(view["structuredContent"]["viewport"]["width"], 320);
    let c = view["structuredContent"]["context"].clone();
    let refused = p.call(
        "browser.navigate",
        json!({"context":c,"page":"../../private.txt"}),
    );
    assert_eq!(refused["isError"], true);
    let nav = p.call("browser.navigate", json!({"context":c,"page":"second"}));
    assert_eq!(nav["structuredContent"]["context"]["generation"], 2);
    assert_eq!(
        nav["structuredContent"]["context"]["origin"],
        "local:second"
    );
    assert_eq!(nav["structuredContent"]["scroll"]["y"], 0);
    assert_eq!(
        p.call("browser.viewport", json!({"context":c}))["isError"],
        true
    );
    let fresh = nav["structuredContent"]["context"].clone();
    assert!(
        p.call(
            "browser.visible_text",
            json!({"context":fresh,"offset":0,"limit":20})
        )
        .to_string()
        .contains("Second fixture")
    );
}
#[test]
fn bounded_malformed_messages_and_wrong_versions_recover() {
    let mut p = Pipe::new(true);
    let malformed =
        p.raw(br#"{"jsonrpc":"2.0","id":1,"method":"tools/call","method":"tools/list"}"#);
    assert_eq!(malformed["error"]["code"], -32700);
    let oversized = p.raw(&vec![b'a'; 70 * 1024]);
    assert_eq!(oversized["error"]["code"], -32700);
    let version=p.raw(br#"{"jsonrpc":"2.0","id":1,"method":"tools/list","params":{"_meta":{"io.modelcontextprotocol/protocolVersion":"1900-01-01","io.modelcontextprotocol/clientCapabilities":{}}}}"#);
    assert_eq!(version["error"]["code"], -32022);
    assert!(p.info()["context"].is_object());
}
#[test]
fn legacy_version_requires_initialize_and_never_accepts_arbitrary_eval() {
    let mut p = Pipe::new(false);
    let uninit = p.raw(br#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#);
    assert_eq!(uninit["error"]["code"], -32602);
    let init=p.raw(br#"{"jsonrpc":"2.0","id":2,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"test","version":"1"}}}"#);
    assert_eq!(init["result"]["protocolVersion"], "2025-11-25");
    p.input
        .as_mut()
        .unwrap()
        .write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n")
        .unwrap();
    let list = p.raw(br#"{"jsonrpc":"2.0","id":3,"method":"tools/list"}"#);
    assert!(list["result"]["tools"].is_array());
    assert!(!list.to_string().contains("eval"));
    let call=p.raw(br#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"browser.eval","arguments":{"code":"1+1"}}}"#);
    assert_eq!(call["result"]["isError"], true);
}

#[test]
fn standalone_stdio_discovers_and_prepares_but_cannot_approve_native_tools() {
    let mut p = Pipe::with_fixture(true, true);
    let c = p.info()["context"].clone();
    let list = p.rpc("tools/list", json!({}));
    assert!(list.to_string().contains("webmcp.prepare"));
    assert!(!list.to_string().contains("webmcp.approve"));
    let discovered = p.call("webmcp.discover", json!({"context":c}));
    assert_eq!(
        discovered["structuredContent"]["tools"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let prep = p.call(
        "webmcp.prepare",
        json!({"context":c,"name":"replace_note","input":{"note":"proposed only"}}),
    );
    assert_eq!(prep["structuredContent"]["status"], "pending_host_approval");
    let request = prep["structuredContent"]["request"].clone();
    assert_eq!(
        p.call("webmcp.approve", json!({"context":c,"request":request}))["isError"],
        true
    );
    assert_eq!(
        p.call("webmcp.status", json!({"context":c,"request":request}))["structuredContent"]["status"],
        "pending_host_approval"
    );
    let nav = p.call("browser.navigate", json!({"context":c,"page":"second"}));
    let nc = nav["structuredContent"]["context"].clone();
    assert_eq!(
        p.call("webmcp.discover", json!({"context":nc}))["isError"],
        true
    );
}

#[test]
fn actual_painted_local_anchor_activates_only_under_navigation_scope() {
    let mut p = Pipe::new(true);
    let c = p.info()["context"].clone();
    let d = p.call(
        "browser.visible_text",
        json!({"context":c,"offset":0,"limit":100}),
    );
    let row = d["structuredContent"]["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| {
            r["paint"]["text"]
                .as_str()
                .is_some_and(|s| s.contains("Next link"))
        })
        .expect("actual painted anchor");
    let clip = &row["clip"];
    let x = clip["x"].as_i64().unwrap() + clip["width"].as_i64().unwrap() / 2;
    let y = clip["y"].as_i64().unwrap() + clip["height"].as_i64().unwrap() / 2;
    assert_eq!(
        p.call(
            "browser.activate_local_link",
            json!({"context":c,"x":159,"y":89})
        )["isError"],
        true
    );
    let mut readonly = Pipe::new(false);
    let ro = readonly.info()["context"].clone();
    assert_eq!(
        readonly.call(
            "browser.activate_local_link",
            json!({"context":ro,"x":x,"y":y})
        )["isError"],
        true
    );
    let nav = p.call(
        "browser.activate_local_link",
        json!({"context":c,"x":x,"y":y}),
    );
    assert_eq!(nav["isError"], false);
    assert_eq!(
        nav["structuredContent"]["context"]["origin"],
        "local:second"
    );
    assert_eq!(nav["structuredContent"]["context"]["generation"], 2);
    assert_eq!(
        p.call(
            "browser.activate_local_link",
            json!({"context":c,"x":x,"y":y})
        )["isError"],
        true
    );
}
