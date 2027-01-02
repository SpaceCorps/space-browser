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
        Self::with_options(writes, fixture_tools, false)
    }
    fn with_options(writes: bool, fixture_tools: bool, semantic: bool) -> Self {
        Self::spawn(
            writes,
            fixture_tools,
            semantic,
            if semantic {
                "semantic.html"
            } else {
                "first.html"
            },
            "160x90",
        )
    }
    fn spawn(
        writes: bool,
        fixture_tools: bool,
        semantic: bool,
        first: &str,
        viewport: &str,
    ) -> Self {
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures");
        let mut command = Command::new(env!("CARGO_BIN_EXE_space-browser-agent-control"));
        command
            .arg("--page")
            .arg(format!("first={}", fixture.join(first).display()))
            .arg("--page")
            .arg(format!("second={}", fixture.join("second.html").display()))
            .args(["--start", "first", "--viewport", viewport]);
        if writes {
            command.args(["--allow-scroll", "--allow-viewport", "--allow-navigation"]);
        }
        if fixture_tools {
            command.args(["--webmcp-fixture", "first"]);
        }
        if semantic {
            command.arg("--allow-semantic-tree");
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

#[test]
fn actual_semantic_mcp_opt_in_pages_real_roles_and_revokes_old_contexts() {
    let mut unapproved = Pipe::new(false);
    let old = unapproved.info();
    assert_eq!(old["scopes"]["semantic_tree"], false);
    assert!(
        !unapproved
            .rpc("tools/list", json!({}))
            .to_string()
            .contains("browser.semantic_tree")
    );
    assert_eq!(
        unapproved.call(
            "browser.semantic_tree",
            json!({"context":old["context"],"offset":0,"limit":3})
        )["isError"],
        true
    );

    let mut p = Pipe::with_options(true, false, true);
    let info = p.info();
    let context = info["context"].clone();
    assert_eq!(info["scopes"]["semantic_tree"], true);
    let tools = p.rpc("tools/list", json!({}));
    let tool = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "browser.semantic_tree")
        .unwrap();
    assert_eq!(tool["annotations"]["readOnlyHint"], true);
    let mut rows = Vec::new();
    let mut offset = 0;
    loop {
        let response = p.call(
            "browser.semantic_tree",
            json!({"context":context,"offset":offset,"limit":3}),
        );
        assert_eq!(response["isError"], false);
        let data = &response["structuredContent"];
        assert_eq!(data["context"], context);
        assert_eq!(data["untrusted_document_data"], true);
        assert_eq!(data["bounds_are_activation_authority"], false);
        let part = data["rows"].as_array().unwrap();
        assert!(part.len() <= 3);
        rows.extend(part.iter().cloned());
        if let Some(next) = data["next"].as_u64() {
            assert!(next > offset);
            offset = next;
        } else {
            break;
        }
        assert!(rows.len() <= 4096);
    }
    let report = json!(rows);
    assert!(!report.to_string().contains("SECRET_"));
    assert!(!report.to_string().contains("https://hidden.example"));
    let nodes = report.as_array().unwrap();
    let ids: std::collections::BTreeSet<_> =
        nodes.iter().map(|n| n["id"].as_u64().unwrap()).collect();
    assert_eq!(ids.len(), nodes.len());
    assert!(
        nodes
            .iter()
            .all(|n| n["parent"].is_null() || ids.contains(&n["parent"].as_u64().unwrap()))
    );
    let find = |name: &str, role: &str| {
        nodes
            .iter()
            .find(|n| n["name"] == name && n["role"] == role)
            .unwrap()
    };
    assert_eq!(find("Semantic overview", "heading")["states"]["level"], 1);
    assert!(find("Visible link", "link")["bounds"].is_object());
    assert_eq!(find("Passphrase", "textbox")["states"]["protected"], true);
    assert_eq!(
        find("Checked fixture", "checkbox")["states"]["checked"],
        "true"
    );
    assert_eq!(
        find("Checked fixture", "checkbox")["states"]["disabled"],
        true
    );
    assert!(find("Lower button", "button")["bounds"].is_null());
    assert!(find("Public summary", "summary")["id"].is_u64());
    assert!(find("Public fallback", "button")["id"].is_u64());
    let repeated = p.call(
        "browser.semantic_tree",
        json!({"context":context,"offset":0,"limit":3}),
    );
    assert_eq!(repeated["structuredContent"]["rows"], json!(&nodes[..3]));
    for invalid in [
        json!({"context":context,"offset":4097,"limit":1}),
        json!({"context":context,"offset":0,"limit":129}),
        json!({"context":context,"offset":0,"limit":1,"url":"https://example.com"}),
    ] {
        assert_eq!(p.call("browser.semantic_tree", invalid)["isError"], true);
    }
    let mut foreign = Pipe::with_options(false, false, true);
    assert_eq!(
        foreign.call(
            "browser.semantic_tree",
            json!({"context":context,"offset":0,"limit":3})
        )["isError"],
        true
    );
    let scrolled = p.call(
        "browser.scroll",
        json!({"context":context,"x":0,"y":1000000}),
    );
    let moved = scrolled["structuredContent"]["context"].clone();
    assert_ne!(context, moved);
    assert_eq!(
        p.call(
            "browser.semantic_tree",
            json!({"context":context,"offset":0,"limit":3})
        )["isError"],
        true
    );
    let actual = p.call(
        "browser.semantic_tree",
        json!({"context":moved,"offset":0,"limit":128}),
    );
    let lower = actual["structuredContent"]["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["name"] == "Lower button" && n["role"] == "button")
        .unwrap();
    assert!(lower["bounds"].is_object());
    let resized = p.call(
        "browser.set_viewport",
        json!({"context":moved,"width":320,"height":180}),
    )["structuredContent"]["context"]
        .clone();
    assert_eq!(
        p.call(
            "browser.semantic_tree",
            json!({"context":moved,"offset":0,"limit":3})
        )["isError"],
        true
    );
    assert_eq!(
        p.call(
            "browser.semantic_tree",
            json!({"context":resized,"offset":0,"limit":3})
        )["isError"],
        false
    );
    let next = p.call(
        "browser.navigate",
        json!({"context":resized,"page":"second"}),
    )["structuredContent"]["context"]
        .clone();
    assert_eq!(
        p.call(
            "browser.semantic_tree",
            json!({"context":resized,"offset":0,"limit":3})
        )["isError"],
        true
    );
    let fresh = p.call(
        "browser.semantic_tree",
        json!({"context":next,"offset":0,"limit":128}),
    );
    assert!(fresh.to_string().contains("Second fixture"));
    assert!(!fresh.to_string().contains("Semantic overview"));
}

#[test]
fn semantic_node_uses_exact_existing_opt_in_projection_and_current_view() {
    let mut unapproved = Pipe::new(false);
    let unapproved_context = unapproved.info()["context"].clone();
    assert!(
        !unapproved
            .rpc("tools/list", json!({}))
            .to_string()
            .contains("browser.semantic_node")
    );
    assert_eq!(
        unapproved.call(
            "browser.semantic_node",
            json!({"context":unapproved_context,"id":0})
        )["isError"],
        true
    );

    let mut p = Pipe::with_options(true, false, true);
    let context = p.info()["context"].clone();
    let tools = p.rpc("tools/list", json!({}));
    let tool = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "browser.semantic_node")
        .unwrap();
    assert_eq!(tool["annotations"]["readOnlyHint"], true);

    fn query(p: &mut Pipe, context: &Value, selector: &str) -> u64 {
        let response = p.call(
            "browser.query_selector",
            json!({"context":context,"selector":selector,"limit":1}),
        );
        assert_eq!(response["isError"], false);
        response["structuredContent"]["ids"][0].as_u64().unwrap()
    }
    fn lookup(p: &mut Pipe, context: &Value, id: u64) -> Value {
        let response = p.call("browser.semantic_node", json!({"context":context,"id":id}));
        assert_eq!(response["isError"], false);
        let data = &response["structuredContent"];
        assert_eq!(data["context"], *context);
        assert_eq!(data["untrusted_document_data"], true);
        assert_eq!(data["bounds_are_activation_authority"], false);
        assert!(!data.to_string().contains("SECRET_"));
        assert!(!data.to_string().contains("https://hidden.example"));
        data["row"].clone()
    }
    fn page(p: &mut Pipe, context: &Value) -> Vec<Value> {
        let response = p.call(
            "browser.semantic_tree",
            json!({"context":context,"offset":0,"limit":128}),
        );
        assert_eq!(response["isError"], false);
        assert!(response["structuredContent"]["next"].is_null());
        response["structuredContent"]["rows"]
            .as_array()
            .unwrap()
            .clone()
    }

    let heading = query(&mut p, &context, "h1");
    let protected = query(&mut p, &context, "#secret");
    let concealed = query(&mut p, &context, "#concealed");
    let hidden = query(&mut p, &context, ".hidden");
    let rows = page(&mut p, &context);
    for id in [heading, protected] {
        let row = lookup(&mut p, &context, id);
        assert_eq!(row, *rows.iter().find(|r| r["id"] == id).unwrap());
    }
    assert_eq!(
        lookup(&mut p, &context, heading)["name"],
        "Semantic overview"
    );
    assert_eq!(
        lookup(&mut p, &context, protected)["states"]["protected"],
        true
    );
    assert!(lookup(&mut p, &context, concealed).is_null());
    assert!(lookup(&mut p, &context, hidden).is_null());
    assert!(lookup(&mut p, &context, 39_999).is_null());
    for invalid in [
        json!({"context":context,"id":40000}),
        json!({"context":context,"id":-1}),
        json!({"context":context,"id":"1"}),
        json!({"context":context,"id":1.5}),
        json!({"context":context,"id":heading,"url":"https://example.test/"}),
        json!({"context":context}),
    ] {
        assert_eq!(p.call("browser.semantic_node", invalid)["isError"], true);
    }
    let mut foreign = Pipe::with_options(false, false, true);
    assert_eq!(
        foreign.call(
            "browser.semantic_node",
            json!({"context":context,"id":heading})
        )["isError"],
        true
    );

    let moved = p.call(
        "browser.scroll",
        json!({"context":context,"x":0,"y":1000000}),
    )["structuredContent"]["context"]
        .clone();
    assert_ne!(context, moved);
    assert_eq!(
        p.call(
            "browser.semantic_node",
            json!({"context":context,"id":heading})
        )["isError"],
        true
    );
    let moved_row = lookup(&mut p, &moved, heading);
    assert!(moved_row["bounds"].is_null());
    assert_eq!(
        moved_row,
        *page(&mut p, &moved)
            .iter()
            .find(|r| r["id"] == heading)
            .unwrap()
    );
    let resized = p.call(
        "browser.set_viewport",
        json!({"context":moved,"width":320,"height":180}),
    )["structuredContent"]["context"]
        .clone();
    assert_eq!(
        p.call(
            "browser.semantic_node",
            json!({"context":moved,"id":heading})
        )["isError"],
        true
    );
    let resized_row = lookup(&mut p, &resized, heading);
    assert_eq!(
        resized_row,
        *page(&mut p, &resized)
            .iter()
            .find(|r| r["id"] == heading)
            .unwrap()
    );
    let next = p.call(
        "browser.navigate",
        json!({"context":resized,"page":"second"}),
    )["structuredContent"]["context"]
        .clone();
    assert_eq!(
        p.call(
            "browser.semantic_node",
            json!({"context":resized,"id":heading})
        )["isError"],
        true
    );
    let fresh = page(&mut p, &next);
    let fresh_heading = fresh
        .iter()
        .find(|row| row["name"] == "Second fixture")
        .unwrap();
    assert_eq!(
        lookup(&mut p, &next, fresh_heading["id"].as_u64().unwrap()),
        *fresh_heading
    );
    assert_eq!(p.info()["context"], next);
}

#[test]
fn actual_responsive_viewport_recomputes_paint_and_semantics_atomically() {
    let mut p = Pipe::spawn(true, false, true, "responsive.html", "411x587");
    let small = p.info()["context"].clone();
    let read = |p: &mut Pipe, context: &Value| {
        p.call(
            "browser.visible_text",
            json!({"context":context,"offset":0,"limit":128}),
        )["structuredContent"]["rows"]
            .clone()
    };
    let semantics = |p: &mut Pipe, context: &Value| {
        p.call(
            "browser.semantic_tree",
            json!({"context":context,"offset":0,"limit":128}),
        )["structuredContent"]["rows"]
            .clone()
    };
    fn font(rows: &Value, text: &str) -> u64 {
        rows.as_array()
            .unwrap()
            .iter()
            .find(|r| r["paint"]["text"] == text)
            .unwrap()["paint"]["font_px"]
            .as_u64()
            .unwrap()
    }
    fn heading_bounds(rows: &Value) -> Value {
        rows.as_array()
            .unwrap()
            .iter()
            .find(|r| r["role"] == "heading" && r["name"] == "Responsive title")
            .unwrap()["bounds"]
            .clone()
    }
    let small_paint = read(&mut p, &small);
    let small_sem = semantics(&mut p, &small);
    assert_eq!(font(&small_paint, "Responsive title"), 21);
    assert_eq!(font(&small_paint, "Responsive paragraph"), 12);
    let no_op = p.call(
        "browser.set_viewport",
        json!({"context":small,"width":411,"height":587}),
    );
    assert_eq!(no_op["structuredContent"]["context"], small);
    assert_eq!(semantics(&mut p, &small), small_sem);
    let wide = p.call(
        "browser.set_viewport",
        json!({"context":small,"width":731,"height":587}),
    )["structuredContent"]["context"]
        .clone();
    assert_ne!(small, wide);
    assert_eq!(
        p.call(
            "browser.semantic_tree",
            json!({"context":small,"offset":0,"limit":4})
        )["isError"],
        true
    );
    let wide_paint = read(&mut p, &wide);
    let wide_sem = semantics(&mut p, &wide);
    assert_eq!(font(&wide_paint, "Responsive title"), 37);
    assert_eq!(font(&wide_paint, "Responsive paragraph"), 22);
    assert!(
        heading_bounds(&wide_sem)["height"].as_u64().unwrap()
            > heading_bounds(&small_sem)["height"].as_u64().unwrap()
    );
    // Wide media activates two finite 600k boxes, exceeding the existing page
    // extent limit. A failed relayout must retain old style, paint and context.
    for requested in [1000, 2049] {
        assert_eq!(
            p.call(
                "browser.set_viewport",
                json!({"context":wide,"width":requested,"height":587})
            )["isError"],
            true
        );
        assert_eq!(p.info()["context"], wide);
        assert_eq!(read(&mut p, &wide), wide_paint);
        assert_eq!(semantics(&mut p, &wide), wide_sem);
    }
    let revisit = p.call(
        "browser.set_viewport",
        json!({"context":wide,"width":411,"height":587}),
    )["structuredContent"]["context"]
        .clone();
    assert_ne!(small, revisit);
    assert_eq!(read(&mut p, &revisit), small_paint);
    assert_eq!(semantics(&mut p, &revisit), small_sem);
    assert_eq!(
        p.call(
            "browser.semantic_tree",
            json!({"context":wide,"offset":0,"limit":4})
        )["isError"],
        true
    );
}
