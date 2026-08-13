use macos_ax_client::{Automation, AxClient, AxCommand, ImportError, Selector, WeChatProfile};
use std::{
    path::Path,
    time::{Duration, Instant},
};

fn helper_path() -> &'static Path {
    Path::new(env!("CARGO_BIN_EXE_macos-ax-client-fake-helper"))
}
fn selector() -> Selector {
    Selector {
        role: "AXButton".to_owned(),
        labels: vec!["Add".to_owned()],
    }
}
fn profile() -> WeChatProfile {
    WeChatProfile {
        bundle_id: "com.tencent.xinWeChat".into(),
        version: "4.1.10".into(),
        locale: "zh-Hans".into(),
        ready_marker: selector(),
        add_button: selector(),
        file_field: selector(),
        open_button: selector(),
        confirm_button: selector(),
        completion_marker: selector(),
        step_timeout_ms: 5_000,
    }
}

#[test]
fn commands_use_swift_externally_tagged_camel_case_json() {
    let command = AxCommand::SetValue {
        bundle_id: "com.example.target".to_owned(),
        process_id: 42,
        version: "1.0".to_owned(),
        selector: Selector {
            role: "AXTextField".to_owned(),
            labels: vec!["Search".to_owned()],
        },
        value: "private input".to_owned(),
    };
    assert_eq!(
        serde_json::to_string(&command).unwrap(),
        r#"{"setValue":{"bundleId":"com.example.target","processId":42,"version":"1.0","selector":{"role":"AXTextField","labels":["Search"]},"value":"private input"}}"#
    );
}

#[test]
fn client_reuses_one_child_and_flushes_each_json_line_request() {
    let mut client = AxClient::spawn(helper_path()).unwrap();
    let first = client
        .request(AxCommand::Snapshot {
            bundle_id: "com.example.target".to_owned(),
            max_depth: 12,
        })
        .unwrap();
    let second = client
        .request(AxCommand::Snapshot {
            bundle_id: "com.example.target".to_owned(),
            max_depth: 12,
        })
        .unwrap();
    let first_title = first.tree.unwrap().title.unwrap();
    let second_title = second.tree.unwrap().title.unwrap();
    let (first_pid, first_sequence) = first_title.split_once(':').unwrap();
    let (second_pid, second_sequence) = second_title.split_once(':').unwrap();
    assert_eq!(first_pid, second_pid);
    assert_eq!(first_sequence, "1");
    assert_eq!(second_sequence, "2");
}

#[test]
fn mutations_recheck_frontmost_before_each_action() {
    let mut client = AxClient::spawn(helper_path()).unwrap();
    client.require_compatible(&profile()).unwrap();
    client.press("com.tencent.xinWeChat", &selector()).unwrap();
    client
        .set_value(
            "com.tencent.xinWeChat",
            &selector(),
            "/private/tmp/sticker.png",
        )
        .unwrap();
}

#[test]
fn malformed_or_eof_helper_output_fails_closed() {
    let mut malformed = AxClient::spawn(helper_path()).unwrap();
    assert_eq!(
        malformed.request(AxCommand::Snapshot {
            bundle_id: "malformed".to_owned(),
            max_depth: 1
        }),
        Err(ImportError::Protocol)
    );
    let started = Instant::now();
    assert_eq!(
        malformed.request(AxCommand::Permission { prompt: false }),
        Err(ImportError::Protocol)
    );
    assert!(started.elapsed() < Duration::from_millis(50));
    let mut eof = AxClient::spawn(helper_path()).unwrap();
    assert_eq!(
        eof.request(AxCommand::Snapshot {
            bundle_id: "eof".to_owned(),
            max_depth: 1
        }),
        Err(ImportError::Protocol)
    );

    let mut unknown_shape = AxClient::spawn(helper_path()).unwrap();
    assert_eq!(
        unknown_shape.request(AxCommand::Snapshot {
            bundle_id: "unknown-shape".to_owned(),
            max_depth: 1
        }),
        Err(ImportError::Protocol)
    );
}

#[test]
fn timeout_and_oversized_frame_poison_the_client_without_hanging_drop() {
    let mut hang = AxClient::spawn_with_timeout(helper_path(), Duration::from_millis(50)).unwrap();
    let started = Instant::now();
    assert_eq!(
        hang.request(AxCommand::Snapshot {
            bundle_id: "hang".into(),
            max_depth: 1
        }),
        Err(ImportError::Protocol)
    );
    assert!(started.elapsed() < Duration::from_secs(1));
    let started = Instant::now();
    drop(hang);
    assert!(started.elapsed() < Duration::from_secs(1));

    let mut oversized = AxClient::spawn(helper_path()).unwrap();
    assert_eq!(
        oversized.request(AxCommand::Snapshot {
            bundle_id: "oversized".into(),
            max_depth: 1
        }),
        Err(ImportError::Protocol)
    );
    let started = Instant::now();
    assert_eq!(
        oversized.request(AxCommand::Permission { prompt: false }),
        Err(ImportError::Protocol)
    );
    assert!(started.elapsed() < Duration::from_millis(50));
}

#[test]
fn semantic_error_does_not_poison_a_valid_child() {
    let mut client = AxClient::spawn(helper_path()).unwrap();
    assert_eq!(
        client.request(AxCommand::Snapshot {
            bundle_id: "error-action".into(),
            max_depth: 1
        }),
        Err(ImportError::UiMismatch)
    );
    assert!(
        client
            .request(AxCommand::ApplicationInfo {
                bundle_id: "com.tencent.xinWeChat".into()
            })
            .is_ok()
    );
}

#[test]
fn oversized_request_poisoning_never_returns_its_value() {
    let mut client = AxClient::spawn(helper_path()).unwrap();
    let value = "x".repeat(64 * 1024);
    assert_eq!(
        client.request(AxCommand::SetValue {
            bundle_id: "com.tencent.xinWeChat".into(),
            process_id: 42,
            version: "4.1.10".into(),
            selector: selector(),
            value
        }),
        Err(ImportError::Protocol)
    );
    assert_eq!(
        client.request(AxCommand::Permission { prompt: false }),
        Err(ImportError::Protocol)
    );
}

#[test]
fn invalid_success_shapes_poison_before_a_second_request() {
    for command in [
        AxCommand::Frontmost {
            bundle_id: "bad-front".into(),
        },
        AxCommand::ApplicationInfo {
            bundle_id: "bad-info".into(),
        },
        AxCommand::CountMatches {
            bundle_id: "bad-count".into(),
            process_id: 42,
            version: "4.1.10".into(),
            selector: selector(),
            max_depth: 1,
        },
    ] {
        let mut client = AxClient::spawn(helper_path()).unwrap();
        assert_eq!(client.request(command), Err(ImportError::Protocol));
        assert_eq!(
            client.request(AxCommand::Permission { prompt: false }),
            Err(ImportError::Protocol)
        );
    }
}

#[test]
fn waits_distinguish_deadline_protocol_and_frontmost_failures() {
    let special = |label: &str| Selector {
        role: "AXButton".into(),
        labels: vec![label.into()],
    };
    let mut delayed = AxClient::spawn_with_timeout(helper_path(), Duration::from_secs(1)).unwrap();
    delayed.require_compatible(&profile()).unwrap();
    let started = Instant::now();
    assert_eq!(
        delayed.wait_unique("com.tencent.xinWeChat", &special("delayed-count"), 30),
        Err(ImportError::TimedOut)
    );
    assert!(started.elapsed() < Duration::from_secs(1));
    let mut malformed = AxClient::spawn(helper_path()).unwrap();
    malformed.require_compatible(&profile()).unwrap();
    assert_eq!(
        malformed.wait_unique("com.tencent.xinWeChat", &special("malformed-count"), 500),
        Err(ImportError::Protocol)
    );
    let mut invalid = AxClient::spawn(helper_path()).unwrap();
    invalid.require_compatible(&profile()).unwrap();
    assert_eq!(
        invalid.wait_unique("com.tencent.xinWeChat", &special("invalid-count"), 500),
        Err(ImportError::Protocol)
    );
    let mut frontmost = AxClient::spawn(helper_path()).unwrap();
    frontmost.require_compatible(&profile()).unwrap();
    assert_eq!(
        frontmost.wait_unique("com.tencent.xinWeChat", &special("frontmost-count"), 500),
        Err(ImportError::UiMismatch)
    );
}

#[test]
fn helper_error_codes_map_without_exposing_response_message() {
    let cases = [
        ("error-permission", ImportError::PermissionDenied),
        ("error-closed", ImportError::TargetClosed),
        ("error-frontmost", ImportError::UiMismatch),
        ("error-missing", ImportError::UiMismatch),
        ("error-ambiguous", ImportError::UiMismatch),
        ("error-action", ImportError::UiMismatch),
        ("error-invalid", ImportError::Protocol),
        ("error-unknown", ImportError::Protocol),
    ];
    for (bundle_id, expected) in cases {
        let mut client = AxClient::spawn(helper_path()).unwrap();
        assert_eq!(
            client.request(AxCommand::Snapshot {
                bundle_id: bundle_id.to_owned(),
                max_depth: 1
            }),
            Err(expected)
        );
    }
}
