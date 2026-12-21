use serde_json::{Value, json};

use super::Session;

type Test<T = ()> = Result<T, Box<dyn std::error::Error>>;

const ROOT: &str = "22570e9d-aee2-4c55-a3a6-c0c1331d998b";

fn request(id: i32, method: &str, params: Value) -> Value {
    Value::Object(
        [
            ("jsonrpc".into(), json!("2.0")),
            ("id".into(), json!(id)),
            ("method".into(), json!(method)),
            ("params".into(), params),
        ]
        .into_iter()
        .collect(),
    )
}

fn initialize() -> Value {
    request(
        1,
        "initialize",
        json!({
            "protocolVersion":"2025-06-18", "capabilities":{},
            "clientInfo":{"name":"tester","version":"1"}
        }),
    )
}

fn exchange(session: &mut Session, input: &Value) -> Test<Value> {
    let mut dispatched = false;
    let reply = session.handle(&serde_json::to_vec(input)?, |_, _| {
        dispatched = true;
        Ok(Value::Null)
    });
    assert!(!dispatched);
    Ok(serde_json::from_slice(&reply.ok_or("нет ответа")?)?)
}

fn confirm(session: &mut Session) {
    let message = br#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#;
    assert_eq!(session.handle(message, |_, _| Ok(Value::Null)), None);
}

fn connected() -> Test<Session> {
    let mut session = Session::default();
    exchange(&mut session, &initialize())?;
    confirm(&mut session);
    Ok(session)
}

#[test]
fn handshake_negotiates_version_and_waits_for_confirmation() -> Test {
    let mut session = Session::default();
    confirm(&mut session);
    let reply = exchange(&mut session, &initialize())?;
    assert_eq!(
        reply.pointer("/result/protocolVersion"),
        Some(&json!("2025-11-25"))
    );
    assert_eq!(session.name(), None);
    let list = request(2, "tools/list", json!({}));
    assert_eq!(
        exchange(&mut session, &list)?.pointer("/error/code"),
        Some(&json!(-32002))
    );

    confirm(&mut session);

    assert_eq!(session.name(), Some("tester"));
    let repeated = request(3, "initialize", json!({}));
    assert_eq!(
        exchange(&mut session, &repeated)?.pointer("/error/code"),
        Some(&json!(-32600))
    );
    Ok(())
}

#[test]
fn ping_keeps_string_id_and_rejects_reuse() -> Test {
    let mut session = Session::default();
    let input = json!({"jsonrpc":"2.0","id":"p","method":"ping"});
    let reply = exchange(&mut session, &input)?;
    assert_eq!(reply, json!({"jsonrpc":"2.0","id":"p","result":{}}));
    assert_eq!(
        exchange(&mut session, &input)?.pointer("/error/code"),
        Some(&json!(-32600))
    );
    Ok(())
}

#[test]
fn invalid_envelopes_do_not_dispatch() -> Test {
    for input in [
        json!([]),
        json!({"jsonrpc":"1.0","id":2,"method":"ping"}),
        json!({"jsonrpc":"2.0","id":null,"method":"ping"}),
        json!({"jsonrpc":"2.0","id":1.5,"method":"ping"}),
        json!({"jsonrpc":"2.0","id":true,"method":"ping"}),
        json!({"jsonrpc":"2.0","id":2,"method":false}),
        json!({"jsonrpc":"2.0","id":2,"method":"ping","result":{}}),
        json!({"jsonrpc":"2.0","id":2,"method":"ping","error":{}}),
        json!({"jsonrpc":"2.0","id":"a".repeat(129),"method":"ping"}),
    ] {
        let reply = exchange(&mut connected()?, &input)?;
        assert_eq!(reply.pointer("/error/code"), Some(&json!(-32600)));
    }
    Ok(())
}

#[test]
fn invalid_initialize_cannot_activate_client() -> Test {
    for params in [json!([]), json!({}), json!({"clientInfo":{"name":"x"}})] {
        let mut session = Session::default();
        let input = request(1, "initialize", params);
        let reply = exchange(&mut session, &input)?;
        assert_eq!(reply.pointer("/error/code"), Some(&json!(-32602)));
        confirm(&mut session);
        assert_eq!(session.name(), None);
    }
    Ok(())
}

#[test]
fn rejected_calls_never_reach_the_application() -> Test {
    for params in [
        json!({"name":"write_file"}),
        json!({"name":"read_selection","arguments":[]}),
        json!({"name":"read_graph","task":{}}),
    ] {
        let reply = exchange(&mut connected()?, &request(2, "tools/call", params))?;
        assert_eq!(reply.pointer("/error/code"), Some(&json!(-32602)));
    }
    Ok(())
}

#[test]
fn bad_tool_input_returns_a_recoverable_error() -> Test {
    for params in [
        json!({"name":"list_roots","arguments":{"unexpected":true}}),
        json!({"name":"read_graph","arguments":{"limit":-1}}),
        json!({"name":"read_graph","arguments":{"limit":201}}),
        json!({"name":"read_graph","arguments":{"root":"a/b"}}),
        json!({"name":"read_file","arguments":{"root":ROOT,"path":"a","limit":65537}}),
        json!({"name":"search_files","arguments":{"query":" "}}),
        json!({"name":"search_files","arguments":{"query":"a\nb"}}),
        json!({"name":"read_graph","arguments":{"offset":1.1}}),
        json!({"name":"read_selection","arguments":{"write":true}}),
        json!({"name":"search_files","arguments":{"query":"x".repeat(8192)}}),
        json!({"name":"focus_file","arguments":{"path":"a.rs"}}),
        json!({"name":"read_file","arguments":{"root":ROOT,"path":"a/../b"}}),
        json!({"name":"read_file","arguments":{"root":ROOT,"path":"/tmp/x"}}),
        json!({"name":"focus_file","arguments":{"root":ROOT,"path":"C:\\tmp"}}),
        json!({"name":"show_note_files","arguments":{}}),
        json!({"name":"publish_note","arguments":{"title":"A","body":"B","files":null}}),
        json!({"name":"publish_note","arguments":{"title":"A","body":"B","files":[{"path":"a"}]}}),
        json!({"name":"update_note","arguments":{"id":"a","title":"A","body":"B","files":[{"root":ROOT,"path":"../b"}]}}),
        json!({"name":"publish_note","arguments":{"title":"A","body":"B","files":[{"root":ROOT,"path":"a","extra":0}]}}),
        json!({"name":"publish_note","arguments":{"title":"A","body":"B","files":[{"root":ROOT,"path":"a","fragments":[{"symbol":"run"}]}]}}),
        json!({"name":"publish_note","arguments":{"title":"A","body":"B","files":[{"root":ROOT,"path":"a","version":"v","fragments":[{"start":0,"end":2}]}]}}),
        json!({"name":"publish_note","arguments":{"title":"A","body":"B","files":[{"root":ROOT,"path":"a","version":"v","fragments":[{"start":2,"end":1}]}]}}),
        json!({"name":"publish_note","arguments":{"title":"A","body":"B","files":[{"root":ROOT,"path":"a","version":"v","fragments":[{"symbol":"run","start":1,"end":2}]}]}}),
    ] {
        let reply = exchange(&mut connected()?, &request(2, "tools/call", params))?;
        assert_eq!(reply.pointer("/result/isError"), Some(&json!(true)));
    }
    Ok(())
}

#[test]
fn invalid_root_returns_discovery_instructions_without_dispatch() -> Test {
    for params in [
        json!({"name":"search_files","arguments":{"query":"main","root":"project"}}),
        json!({"name":"search_files","arguments":{"query":"main","root":"/private/project"}}),
        json!({"name":"search_files","arguments":{"query":"main","root":42}}),
        json!({"name":"publish_note","arguments":{"title":"A","body":"B","files":[{"root":"project","path":"main.rs"}]}}),
    ] {
        let reply = exchange(&mut connected()?, &request(2, "tools/call", params))?;
        assert_eq!(reply.pointer("/result/isError"), Some(&json!(true)));
        let message = reply
            .pointer("/result/content/0/text")
            .and_then(Value::as_str)
            .ok_or("нет сообщения об ошибке")?;
        assert!(message.contains("list_roots") && message.contains("UUID"));
        assert!(!message.contains("/private/project"));
    }
    Ok(())
}

#[test]
fn publish_note_accepts_body_at_the_utf8_byte_limit() -> Test {
    // Arrange: 32768 букв по два байта каждая.
    let body = "я".repeat(32_768);
    let input = request(
        2,
        "tools/call",
        json!({"name":"publish_note","arguments":{"title":"Тема","body":body}}),
    );

    // Act: отправляем заметку через MCP.
    let reply = connected()?
        .handle(&serde_json::to_vec(&input)?, |_, args| {
            assert_eq!(
                args.get("body").and_then(Value::as_str),
                Some(body.as_str())
            );
            Ok(json!({"id":"note"}))
        })
        .ok_or("нет ответа")?;

    // Assert: протокол передал тело без изменений и вернул результат команды.
    let reply: Value = serde_json::from_slice(&reply)?;
    assert_eq!(reply.pointer("/result/isError"), Some(&json!(false)));
    Ok(())
}

#[test]
fn publish_note_rejects_invalid_bodies_without_dispatch() -> Test {
    for (scenario, body) in [
        ("65537 байт UTF-8", format!("{}x", "я".repeat(32_768))),
        ("встроенный NUL", "до\0после".to_owned()),
        ("только пробельные символы", " \t\n".to_owned()),
    ] {
        // Arrange: остальная часть запроса корректна.
        let params = json!({"name":"publish_note","arguments":{"title":"Тема","body":body}});

        // Act: протокол проверяет аргументы до вызова команды.
        let reply = exchange(&mut connected()?, &request(2, "tools/call", params))?;

        // Assert: недопустимое тело даёт ошибку инструмента, а не сеанса.
        assert_eq!(
            reply.pointer("/result/isError"),
            Some(&json!(true)),
            "{scenario}"
        );
    }
    Ok(())
}

#[test]
fn publish_note_accepts_symbols_and_line_ranges_with_a_version() -> Test {
    let args = json!({
        "title":"Тема","body":"Ответ",
        "files":[{"root":ROOT,"path":"src/main.rs","version":"v",
                  "fragments":[{"symbol":"run"},{"start":1,"end":3},{"start":4,"end":4}]}]
    });
    let input = request(
        2,
        "tools/call",
        json!({"name":"publish_note","arguments":args}),
    );
    let reply = connected()?
        .handle(&serde_json::to_vec(&input)?, |name, actual| {
            assert_eq!(name, "publish_note");
            assert_eq!(actual, args);
            Ok(json!({"id":"note"}))
        })
        .ok_or("нет ответа")?;
    let reply: Value = serde_json::from_slice(&reply)?;
    assert_eq!(reply.pointer("/result/isError"), Some(&json!(false)));
    Ok(())
}

#[test]
fn note_file_schema_restricts_fragment_properties_and_bounds() -> Test {
    let reply = exchange(&mut connected()?, &request(2, "tools/list", json!({})))?;
    let tools = reply
        .pointer("/result/tools")
        .and_then(Value::as_array)
        .ok_or("нет инструментов")?;
    for name in ["publish_note", "update_note"] {
        let file = tools
            .iter()
            .find(|tool| tool.get("name").and_then(Value::as_str) == Some(name))
            .and_then(|tool| tool.pointer("/inputSchema/properties/files/items"))
            .ok_or("нет схемы вложения")?;
        for pointer in [
            "/additionalProperties",
            "/properties/fragments/items/oneOf/0/additionalProperties",
            "/properties/fragments/items/oneOf/1/additionalProperties",
        ] {
            assert_eq!(
                file.pointer(pointer),
                Some(&Value::Bool(false)),
                "{name}: {pointer}"
            );
        }
        for pointer in [
            "/properties/fragments/minItems",
            "/properties/fragments/items/oneOf/1/properties/start/minimum",
            "/properties/fragments/items/oneOf/1/properties/end/minimum",
        ] {
            assert_eq!(
                file.pointer(pointer).and_then(Value::as_u64),
                Some(1),
                "{name}: {pointer}"
            );
        }
    }
    Ok(())
}

#[test]
fn file_tool_publishes_required_fields_and_returns_json_text() -> Test {
    let mut session = connected()?;
    let list = exchange(&mut session, &request(2, "tools/list", json!({})))?;
    let tools = list
        .pointer("/result/tools")
        .and_then(Value::as_array)
        .ok_or("нет списка")?;
    let file = tools
        .iter()
        .find(|t| t.get("name") == Some(&json!("read_file")))
        .ok_or("нет read_file")?;
    let advertised = tools
        .iter()
        .filter_map(|tool| tool.get("name")?.as_str())
        .collect::<Vec<_>>();
    assert_eq!(advertised, super::TOOLS);
    assert_eq!(
        file.pointer("/inputSchema/required"),
        Some(&json!(["root", "path"]))
    );
    assert_eq!(
        file.pointer("/inputSchema/additionalProperties"),
        Some(&json!(false))
    );
    let args = json!({"root":ROOT,"path":"src/main.rs","offset":0,"limit":5});
    let input = request(
        3,
        "tools/call",
        json!({"name":"read_file","arguments":args}),
    );

    let reply = session
        .handle(&serde_json::to_vec(&input)?, |name, actual| {
            assert_eq!(name, "read_file");
            assert_eq!(actual, args);
            Ok(json!({"text":"a\nb"}))
        })
        .ok_or("нет ответа")?;

    assert!(!reply.contains(&b'\n'));
    let result: Value = serde_json::from_slice(&reply)?;
    let text = result
        .pointer("/result/content/0/text")
        .and_then(Value::as_str)
        .ok_or("нет текста")?;
    assert_eq!(serde_json::from_str::<Value>(text)?, json!({"text":"a\nb"}));
    Ok(())
}

#[test]
fn unknown_method_is_not_a_tool_call() -> Test {
    let reply = exchange(&mut connected()?, &request(2, "write_file", json!({})))?;
    assert_eq!(reply.pointer("/error/code"), Some(&json!(-32601)));
    Ok(())
}

#[test]
fn file_schema_declares_numeric_and_path_boundaries() -> Test {
    let reply = exchange(&mut connected()?, &request(2, "tools/list", json!({})))?;
    let properties = reply
        .pointer("/result/tools")
        .and_then(Value::as_array)
        .and_then(|tools| {
            tools
                .iter()
                .find(|t| t.get("name") == Some(&json!("read_file")))
        })
        .and_then(|file| file.pointer("/inputSchema/properties"))
        .ok_or("нет схемы")?;
    assert_eq!(properties.pointer("/path/minLength"), Some(&json!(1)));
    assert_eq!(properties.pointer("/limit/minimum"), Some(&json!(0)));
    assert_eq!(properties.pointer("/offset/minimum"), Some(&json!(0)));
    Ok(())
}

#[test]
fn handshake_checks_each_required_field_independently() -> Test {
    for path in [
        "/params/protocolVersion",
        "/params/clientInfo/version",
        "/params/clientInfo/name",
        "/params/capabilities",
    ] {
        let mut input = initialize();
        *input.pointer_mut(path).ok_or("нет поля")? = Value::Null;
        let reply = exchange(&mut Session::default(), &input)?;
        assert_eq!(reply.pointer("/error/code"), Some(&json!(-32602)));
    }
    Ok(())
}

#[test]
fn confirmation_only_permits_object_metadata() -> Test {
    let mut session = Session::default();
    let mut init = initialize();
    let name = "a".repeat(128);
    *init
        .pointer_mut("/params/clientInfo/name")
        .ok_or("нет имени")? = json!(name);
    exchange(&mut session, &init)?;
    for params in [json!({"_meta":1}), json!({"test":{}}), json!({"_meta":{}})] {
        let input = json!({"jsonrpc":"2.0","method":"notifications/initialized","params":params});
        let response = session.handle(&serde_json::to_vec(&input)?, |_, _| Ok(Value::Null));
        assert!(response.is_none());
        assert_eq!(
            session.name(),
            params
                .get("_meta")
                .filter(|v| v.is_object())
                .map(|_| name.as_str())
        );
    }
    Ok(())
}

#[test]
fn accepts_maximum_frame_and_string_id() -> Test {
    let id = "x".repeat(128);
    let mut input = serde_json::to_vec(&json!({"jsonrpc":"2.0","id":id,"method":"ping"}))?;
    input.resize(super::MAX_BYTES, b' ');
    let response = Session::default()
        .handle(&input, |_, _| Ok(Value::Null))
        .ok_or("нет ответа")?;
    let reply: Value = serde_json::from_slice(&response)?;
    assert_eq!(reply.get("id"), Some(&json!(id)));
    Ok(())
}

#[test]
fn response_buffer_accepts_exact_limit() -> Test {
    let payload = json!("x".repeat(super::MAX_BYTES - 2));
    assert_eq!(super::encode(&payload)?.len(), super::MAX_BYTES);
    Ok(())
}

#[test]
fn exhausted_connection_rejects_new_requests() -> Test {
    let mut session = connected()?;
    session
        .ids
        .extend((0..super::MAX_REQUESTS).map(Value::from));
    let reply = exchange(&mut session, &request(-1, "ping", json!({})))?;
    assert_eq!(reply.pointer("/error/code"), Some(&json!(-32000)));
    Ok(())
}

#[test]
fn tool_errors_hide_internal_details_and_bound_output() -> Test {
    let input = request(2, "tools/call", json!({"name":"read_selection"}));
    for result in [
        Err("/private/project".into()),
        Ok(json!("x".repeat(1_100_000))),
        Ok(json!("\n".repeat(400_000))),
    ] {
        let reply = connected()?
            .handle(&serde_json::to_vec(&input)?, |_, _| result)
            .ok_or("нет ответа")?;
        assert!(reply.len() < 1024);
        let value: Value = serde_json::from_slice(&reply)?;
        assert!(!value.to_string().contains("/private"));
        assert_eq!(value.pointer("/result/isError"), Some(&json!(true)));
    }
    Ok(())
}

#[test]
fn malformed_json_has_no_request_id() -> Test {
    let response = Session::default()
        .handle(b"{", |_, _| Ok(Value::Null))
        .ok_or("нет ответа")?;
    let reply: Value = serde_json::from_slice(&response)?;
    assert_eq!(reply.get("id"), Some(&Value::Null));
    assert_eq!(reply.pointer("/error/code"), Some(&json!(-32700)));
    Ok(())
}

#[test]
fn tool_notification_is_silent_and_does_not_change_the_view() -> Test {
    let mut session = connected()?;
    let input = json!({"jsonrpc":"2.0","method":"tools/call","params":{"name":"focus_file","arguments":{"root":ROOT,"path":"a"}}});
    let mut focused = false;
    let response = session.handle(&serde_json::to_vec(&input)?, |_, _| {
        focused = true;
        Ok(Value::Null)
    });
    assert_eq!(response, None);
    assert!(!focused);
    Ok(())
}

#[test]
fn tools_accept_page_boundaries_and_explicit_note_files() -> Test {
    for params in [
        json!({"name":"read_graph","arguments":{"limit":200}}),
        json!({"name":"search_files","arguments":{"query":"src/a","limit":200}}),
        json!({"name":"search_files","arguments":{"query":"я".repeat(1024)}}),
        json!({"name":"focus_file","arguments":{"root":ROOT,"path":"a/b"}}),
        json!({"name":"publish_note","arguments":{"title":"A","body":"B","files":[{"root":ROOT,"path":"a/b"}]}}),
        json!({"name":"update_note","arguments":{"id":"a","title":"A","body":"B","files":[]}}),
        json!({"name":"show_note_files","arguments":{"id":"a"}}),
    ] {
        let input = request(2, "tools/call", params);
        let response = connected()?
            .handle(&serde_json::to_vec(&input)?, |_, _| Ok(json!({})))
            .ok_or("нет ответа")?;
        let reply: Value = serde_json::from_slice(&response)?;
        assert_eq!(reply.pointer("/result/isError"), Some(&json!(false)));
    }
    Ok(())
}
