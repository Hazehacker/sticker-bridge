use macos_ax_client::{Automation, AxClient, AxCommand, ImportError, Selector};
use std::path::Path;

fn helper_path() -> &'static Path {
    Path::new(env!("CARGO_BIN_EXE_macos-ax-client-fake-helper"))
}
fn selector() -> Selector {
    Selector {
        role: "AXButton".to_owned(),
        labels: vec!["Add".to_owned()],
    }
}

#[test]
fn commands_use_swift_externally_tagged_camel_case_json() {
    let command = AxCommand::SetValue {
        bundle_id: "com.example.target".to_owned(),
        selector: Selector {
            role: "AXTextField".to_owned(),
            labels: vec!["Search".to_owned()],
        },
        value: "private input".to_owned(),
    };
    assert_eq!(
        serde_json::to_string(&command).unwrap(),
        r#"{"setValue":{"bundleId":"com.example.target","selector":{"role":"AXTextField","labels":["Search"]},"value":"private input"}}"#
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
    client.press("com.example.target", &selector()).unwrap();
    client
        .set_value(
            "com.example.target",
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
