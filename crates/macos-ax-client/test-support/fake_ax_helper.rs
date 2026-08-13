use serde_json::{Value, json};
use std::io::{self, BufRead, Write};
use std::time::Duration;

fn main() {
    let stdin = io::stdin();
    let mut stdout = io::stdout().lock();
    let mut sequence = 0_u64;
    let pid = std::process::id();
    let mut frontmost_was_checked = false;
    for line in stdin.lock().lines() {
        let Ok(line) = line else { return };
        let Ok(command) = serde_json::from_str::<Value>(&line) else {
            write_response(
                &mut stdout,
                json!({"ok":false,"errorCode":"InvalidRequest"}),
            );
            continue;
        };
        let Some((name, payload)) = command.as_object().and_then(|object| object.iter().next())
        else {
            write_response(
                &mut stdout,
                json!({"ok":false,"errorCode":"InvalidRequest"}),
            );
            continue;
        };
        let bundle_id = payload
            .get("bundleId")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if name == "snapshot" && bundle_id == "malformed" {
            writeln!(stdout, "{{").unwrap();
            stdout.flush().unwrap();
            continue;
        }
        if name == "snapshot" && bundle_id == "eof" {
            return;
        }
        if name == "snapshot" && bundle_id == "hang" {
            loop {
                std::thread::sleep(Duration::from_secs(60));
            }
        }
        if name == "snapshot" && bundle_id == "oversized" {
            stdout.write_all(&vec![b'x'; 1024 * 1024 + 1]).unwrap();
            stdout.flush().unwrap();
            continue;
        }
        if name == "snapshot" && bundle_id == "unknown-shape" {
            write_response(&mut stdout, json!({"ok":true,"unexpected":true}));
            continue;
        }
        if name == "snapshot"
            && let Some(error_code) = error_code(bundle_id)
        {
            write_response(
                &mut stdout,
                json!({"ok":false,"errorCode":error_code,"message":"/private/tmp/never-returned"}),
            );
            continue;
        }
        match name.as_str() {
            "applicationInfo" => write_response(
                &mut stdout,
                if bundle_id == "bad-info" {
                    json!({"ok":true,"processId":42})
                } else {
                    json!({"ok":true,"processId":42,"version":"4.1.10"})
                },
            ),
            "countMatches" => {
                let label = payload
                    .get("selector")
                    .and_then(|s| s.get("labels"))
                    .and_then(|l| l.get(0))
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if label == "malformed-count" {
                    writeln!(stdout, "{{").unwrap();
                    stdout.flush().unwrap();
                    continue;
                }
                if label == "invalid-count" {
                    write_response(
                        &mut stdout,
                        json!({"ok":false,"errorCode":"InvalidRequest"}),
                    );
                    continue;
                }
                if label == "frontmost-count" {
                    write_response(&mut stdout, json!({"ok":false,"errorCode":"NotFrontmost"}));
                    continue;
                }
                if label == "delayed-count" {
                    std::thread::sleep(Duration::from_millis(100));
                }
                write_response(
                    &mut stdout,
                    if bundle_id == "bad-count" {
                        json!({"ok":true,"matchCount":-1})
                    } else {
                        json!({"ok":true,"matchCount":1})
                    },
                );
            }
            "frontmost" => {
                frontmost_was_checked = true;
                write_response(
                    &mut stdout,
                    if bundle_id == "bad-front" {
                        json!({"ok":true})
                    } else {
                        json!({"ok":true,"frontmost":true})
                    },
                );
            }
            "press" | "setValue" => {
                let ok = frontmost_was_checked;
                frontmost_was_checked = false;
                write_response(
                    &mut stdout,
                    if ok {
                        json!({"ok":true})
                    } else {
                        json!({"ok":false,"errorCode":"ActionFailed"})
                    },
                );
            }
            "snapshot" => {
                sequence += 1;
                write_response(
                    &mut stdout,
                    json!({"ok":true,"tree":{"role":"AXWindow","title":format!("{pid}:{sequence}"),"description":null,"enabled":true,"children":[]}}),
                );
            }
            "permission" => write_response(&mut stdout, json!({"ok":true,"trusted":true})),
            "activate" => write_response(&mut stdout, json!({"ok":true})),
            _ => write_response(
                &mut stdout,
                json!({"ok":false,"errorCode":"InvalidRequest"}),
            ),
        }
    }
}
fn error_code(bundle_id: &str) -> Option<&'static str> {
    match bundle_id {
        "error-permission" => Some("PermissionDenied"),
        "error-closed" => Some("ApplicationNotRunning"),
        "error-frontmost" => Some("NotFrontmost"),
        "error-missing" => Some("SelectorMissing"),
        "error-ambiguous" => Some("SelectorAmbiguous"),
        "error-action" => Some("ActionFailed"),
        "error-invalid" => Some("InvalidRequest"),
        "error-unknown" => Some("Unexpected"),
        _ => None,
    }
}
fn write_response(stdout: &mut impl Write, response: Value) {
    serde_json::to_writer(&mut *stdout, &response).unwrap();
    stdout.write_all(b"\n").unwrap();
    stdout.flush().unwrap();
}
