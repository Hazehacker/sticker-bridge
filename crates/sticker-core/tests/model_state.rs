use sticker_core::{ItemState, Platform, StickerError, StickerId};

#[test]
fn importing_must_verify_before_success() {
    assert_eq!(
        ItemState::Importing.next(ItemState::Verified),
        Err(StickerError::InvalidTransition)
    );
    assert_eq!(
        ItemState::Importing.next(ItemState::Verifying),
        Ok(ItemState::Verifying)
    );
    assert_eq!(
        ItemState::Verifying.next(ItemState::Verified),
        Ok(ItemState::Verified)
    );
}

#[test]
fn unverified_does_not_retry_automatically() {
    assert_eq!(
        ItemState::Unverified.next(ItemState::Queued),
        Err(StickerError::InvalidTransition)
    );
}

#[test]
fn identifiers_do_not_contain_account_data() {
    let id = StickerId::new();
    assert_eq!(id.to_string().len(), 36);
    assert_eq!(StickerId::parse(&id.to_string()).unwrap(), id);
    assert_eq!(Platform::Qq.bundle_id(), "com.tencent.qq");
    assert_eq!(Platform::Wechat.bundle_id(), "com.tencent.xinWeChat");
    assert_eq!(
        ItemState::parse(ItemState::Verifying.as_str()).unwrap(),
        ItemState::Verifying
    );
}
