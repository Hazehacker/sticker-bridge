use crate::ImportError;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Selector {
    pub role: String,
    pub labels: Vec<String>,
}

impl Selector {
    pub fn validate(&self) -> Result<(), ImportError> {
        if self.role.trim().is_empty()
            || self.labels.is_empty()
            || self.labels.iter().any(|label| label.trim().is_empty())
        {
            return Err(ImportError::Protocol);
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WeChatProfile {
    pub bundle_id: String,
    pub version: String,
    pub locale: String,
    pub ready_marker: Selector,
    pub add_button: Selector,
    pub file_field: Selector,
    pub open_button: Selector,
    pub confirm_button: Selector,
    pub completion_marker: Selector,
    pub step_timeout_ms: u64,
}

impl WeChatProfile {
    pub const MAX_TIMEOUT_MS: u64 = 60_000;
    pub fn load(path: impl AsRef<Path>) -> Result<Self, ImportError> {
        let bytes = std::fs::read(path).map_err(|_| ImportError::Protocol)?;
        let profile = serde_json::from_slice::<Self>(&bytes).map_err(|_| ImportError::Protocol)?;
        profile.validate()?;
        Ok(profile)
    }
    pub fn validate(&self) -> Result<(), ImportError> {
        if self.bundle_id.trim().is_empty()
            || self.version.trim().is_empty()
            || self.locale.trim().is_empty()
            || self.step_timeout_ms == 0
            || self.step_timeout_ms > Self::MAX_TIMEOUT_MS
        {
            return Err(ImportError::Protocol);
        }
        for selector in [
            &self.ready_marker,
            &self.add_button,
            &self.file_field,
            &self.open_button,
            &self.confirm_button,
            &self.completion_marker,
        ] {
            selector.validate()?;
        }
        Ok(())
    }
}
