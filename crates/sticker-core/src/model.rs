use serde::{Deserialize, Serialize};
use std::fmt;
use thiserror::Error;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Platform {
    Qq,
    Wechat,
}

impl Platform {
    pub const fn bundle_id(self) -> &'static str {
        match self {
            Self::Qq => "com.tencent.qq",
            Self::Wechat => "com.tencent.xinWeChat",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct StickerId(Uuid);

impl StickerId {
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }

    pub fn parse(value: &str) -> Result<Self, uuid::Error> {
        Uuid::parse_str(value).map(Self)
    }
}

impl Default for StickerId {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for StickerId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ItemState {
    Discovered,
    Selected,
    Staged,
    Normalized,
    Queued,
    Importing,
    Verifying,
    Verified,
    Unverified,
    Failed,
    Skipped,
}

impl ItemState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Discovered => "Discovered",
            Self::Selected => "Selected",
            Self::Staged => "Staged",
            Self::Normalized => "Normalized",
            Self::Queued => "Queued",
            Self::Importing => "Importing",
            Self::Verifying => "Verifying",
            Self::Verified => "Verified",
            Self::Unverified => "Unverified",
            Self::Failed => "Failed",
            Self::Skipped => "Skipped",
        }
    }

    pub fn parse(value: &str) -> Result<Self, StickerError> {
        match value {
            "Discovered" => Ok(Self::Discovered),
            "Selected" => Ok(Self::Selected),
            "Staged" => Ok(Self::Staged),
            "Normalized" => Ok(Self::Normalized),
            "Queued" => Ok(Self::Queued),
            "Importing" => Ok(Self::Importing),
            "Verifying" => Ok(Self::Verifying),
            "Verified" => Ok(Self::Verified),
            "Unverified" => Ok(Self::Unverified),
            "Failed" => Ok(Self::Failed),
            "Skipped" => Ok(Self::Skipped),
            other => Err(StickerError::UnknownState(other.to_owned())),
        }
    }

    pub fn next(self, target: Self) -> Result<Self, StickerError> {
        let allowed = matches!(
            (self, target),
            (Self::Discovered, Self::Selected)
                | (Self::Selected, Self::Staged)
                | (Self::Staged, Self::Normalized)
                | (Self::Normalized, Self::Queued)
                | (Self::Queued, Self::Importing)
                | (Self::Importing, Self::Verifying)
                | (Self::Verifying, Self::Verified)
                | (Self::Verifying, Self::Unverified)
                | (Self::Importing, Self::Failed)
                | (Self::Failed, Self::Queued)
                | (Self::Normalized, Self::Skipped)
        );
        allowed
            .then_some(target)
            .ok_or(StickerError::InvalidTransition)
    }
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum StickerError {
    #[error("invalid migration item state transition")]
    InvalidTransition,
    #[error("unknown migration item state: {0}")]
    UnknownState(String),
}
