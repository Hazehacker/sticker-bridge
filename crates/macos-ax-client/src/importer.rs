use crate::{Selector, WeChatProfile};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ImportError {
    #[error("UI did not match the expected state")]
    UiMismatch,
    #[error("Accessibility permission is required")]
    PermissionDenied,
    #[error("target application is closed")]
    TargetClosed,
    #[error("UI transition timed out")]
    TimedOut,
    #[error("media path must be absolute UTF-8")]
    InvalidMediaPath,
    #[error("Accessibility helper protocol failed")]
    Protocol,
}

pub trait Automation {
    fn require_compatible(&mut self, profile: &WeChatProfile) -> Result<(), ImportError>;
    fn require_frontmost(&mut self, bundle_id: &str) -> Result<(), ImportError>;
    fn require_unique(&mut self, bundle_id: &str, selector: &Selector) -> Result<(), ImportError>;
    fn press(&mut self, bundle_id: &str, selector: &Selector) -> Result<(), ImportError>;
    fn set_value(
        &mut self,
        bundle_id: &str,
        selector: &Selector,
        value: &str,
    ) -> Result<(), ImportError>;
    fn wait_unique(
        &mut self,
        bundle_id: &str,
        selector: &Selector,
        timeout_ms: u64,
    ) -> Result<(), ImportError>;
    fn wait_absent(
        &mut self,
        bundle_id: &str,
        selector: &Selector,
        timeout_ms: u64,
    ) -> Result<(), ImportError>;
}

pub fn import_one(
    automation: &mut impl Automation,
    profile: &WeChatProfile,
    media_path: &Path,
) -> Result<(), ImportError> {
    if !media_path.is_absolute() {
        return Err(ImportError::InvalidMediaPath);
    }
    let media = media_path.to_str().ok_or(ImportError::InvalidMediaPath)?;
    profile.validate()?;
    automation.require_compatible(profile)?;
    automation.require_frontmost(&profile.bundle_id)?;
    automation.require_unique(&profile.bundle_id, &profile.ready_marker)?;
    automation.press(&profile.bundle_id, &profile.add_button)?;
    automation.wait_unique(
        &profile.bundle_id,
        &profile.file_field,
        profile.step_timeout_ms,
    )?;
    automation.set_value(&profile.bundle_id, &profile.file_field, media)?;
    automation.press(&profile.bundle_id, &profile.open_button)?;
    automation.wait_unique(
        &profile.bundle_id,
        &profile.confirm_button,
        profile.step_timeout_ms,
    )?;
    automation.press(&profile.bundle_id, &profile.confirm_button)?;
    automation.wait_absent(
        &profile.bundle_id,
        &profile.confirm_button,
        profile.step_timeout_ms,
    )?;
    automation.wait_unique(
        &profile.bundle_id,
        &profile.completion_marker,
        profile.step_timeout_ms,
    )
}
