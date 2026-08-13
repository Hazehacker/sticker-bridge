use macos_ax_client::{Automation, ImportError, Selector, WeChatProfile, import_one};
use std::{collections::VecDeque, path::Path};

struct FakeAutomation {
    events: VecDeque<&'static str>,
}

impl Automation for FakeAutomation {
    fn require_frontmost(&mut self, _: &str) -> Result<(), ImportError> {
        self.expect("frontmost")
    }
    fn require_unique(&mut self, _: &str, _: &Selector) -> Result<(), ImportError> {
        self.expect("unique")
    }
    fn press(&mut self, _: &str, _: &Selector) -> Result<(), ImportError> {
        self.expect("press")
    }
    fn set_value(&mut self, _: &str, _: &Selector, _: &str) -> Result<(), ImportError> {
        self.expect("set")
    }
    fn wait_unique(&mut self, _: &str, _: &Selector, _: u64) -> Result<(), ImportError> {
        self.expect("wait")
    }
    fn wait_absent(&mut self, _: &str, _: &Selector, _: u64) -> Result<(), ImportError> {
        self.expect("absent")
    }
}

impl FakeAutomation {
    fn expect(&mut self, name: &'static str) -> Result<(), ImportError> {
        (self.events.pop_front() == Some(name))
            .then_some(())
            .ok_or(ImportError::UiMismatch)
    }
}

#[test]
fn imports_only_after_every_expected_ui_transition() {
    let mut fake = FakeAutomation {
        events: VecDeque::from([
            "frontmost",
            "unique",
            "press",
            "wait",
            "set",
            "press",
            "wait",
            "press",
            "absent",
            "wait",
        ]),
    };
    import_one(&mut fake, &profile(), Path::new("/private/tmp/sticker.png")).unwrap();
    assert!(fake.events.is_empty());
}

#[test]
fn missing_expected_transition_stops_before_next_action() {
    let mut fake = FakeAutomation {
        events: VecDeque::from(["frontmost", "wrong", "press"]),
    };
    assert_eq!(
        import_one(&mut fake, &profile(), Path::new("/private/tmp/sticker.png")),
        Err(ImportError::UiMismatch)
    );
    assert_eq!(fake.events, VecDeque::from(["press"]));
}

#[test]
fn relative_media_path_fails_before_any_automation_event() {
    let mut fake = FakeAutomation {
        events: VecDeque::new(),
    };
    assert_eq!(
        import_one(&mut fake, &profile(), Path::new("sticker.png")),
        Err(ImportError::InvalidMediaPath)
    );
    assert!(fake.events.is_empty());
}

#[cfg(unix)]
#[test]
fn non_utf8_media_path_fails_before_any_automation_event() {
    use std::os::unix::ffi::OsStringExt;
    let path = std::path::PathBuf::from(std::ffi::OsString::from_vec(vec![b'/', 0xff]));
    let mut fake = FakeAutomation {
        events: VecDeque::new(),
    };
    assert_eq!(
        import_one(&mut fake, &profile(), &path),
        Err(ImportError::InvalidMediaPath)
    );
    assert!(fake.events.is_empty());
}

#[test]
fn invalid_selector_or_timeout_fails_before_any_automation_event() {
    let mut invalid_selector = profile();
    invalid_selector.add_button.role = " \n ".to_owned();
    let mut fake = FakeAutomation {
        events: VecDeque::new(),
    };
    assert_eq!(
        import_one(
            &mut fake,
            &invalid_selector,
            Path::new("/private/tmp/sticker.png")
        ),
        Err(ImportError::Protocol)
    );
    assert!(fake.events.is_empty());
    let mut zero_timeout = profile();
    zero_timeout.step_timeout_ms = 0;
    assert_eq!(
        import_one(
            &mut fake,
            &zero_timeout,
            Path::new("/private/tmp/sticker.png")
        ),
        Err(ImportError::Protocol)
    );
    assert!(fake.events.is_empty());
}

fn profile() -> WeChatProfile {
    let selector = || Selector {
        role: "AXButton".to_owned(),
        labels: vec!["test".to_owned()],
    };
    WeChatProfile {
        bundle_id: "com.tencent.xinWeChat".to_owned(),
        version: "4.1.10".to_owned(),
        locale: "zh-Hans".to_owned(),
        ready_marker: Selector {
            role: "AXWindow".to_owned(),
            labels: vec!["test".to_owned()],
        },
        add_button: selector(),
        file_field: Selector {
            role: "AXTextField".to_owned(),
            labels: vec!["test".to_owned()],
        },
        open_button: selector(),
        confirm_button: selector(),
        completion_marker: Selector {
            role: "AXWindow".to_owned(),
            labels: vec!["test".to_owned()],
        },
        step_timeout_ms: 5_000,
    }
}
