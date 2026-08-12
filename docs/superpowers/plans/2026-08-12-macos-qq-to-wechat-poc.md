# macOS QQ → 微信可行性 PoC Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 在当前 macOS 测试环境中，以可重复证据验证“只读提取 QQ 个人收藏、通过微信可见界面批量导入、重新扫描微信数据并唯一验证结果”三个硬门槛。

**Architecture:** PoC 不先搭建 Tauri 产品外壳，而是使用 Rust workspace 实现跨平台领域模型、媒体指纹、只读扫描、验证和持久化任务，使用一个极薄的 Swift CLI helper 封装 macOS Accessibility。Rust CLI 通过 JSON Lines 调用 helper；所有真实账号路径、媒体和未脱敏证据只写入被 Git 忽略的 `target/poc/`。

**Tech Stack:** Rust 1.97.1、Rust 2024 edition、Swift 6.2.4、Swift Package Manager、SQLite、macOS ApplicationServices/AppKit、QQ 6.9.96、微信 4.1.10。

## Global Constraints

- PoC 仅处理个人收藏/自定义表情，不处理官方或付费表情包、聊天记录。
- 首个方向固定为 macOS QQ → 微信；反向迁移不属于本计划。
- 源数据只读；禁止写 QQ 或微信数据库、索引和缓存。
- 目标导入只通过用户可见的微信界面执行；禁止注入、Hook、固定坐标盲点、Root 或绕过系统权限。
- 表情、缩略图、内容指纹、任务状态和日志全程留在本机。
- 核心无 LLM、视觉大模型、云 API、GPU 和模型下载依赖。
- 只有目标侧找到唯一匹配项才可标记 `Verified`；无法唯一确认必须标记 `Unverified`。
- 未知客户端版本、权限缺失或 Accessibility 控件树不匹配时禁止自动执行。
- 每个迁移项状态转换必须持久化；中断恢复先验证目标，不能直接重复导入。
- 真实环境只使用测试账号和程序生成的测试表情；不得提交真实账号数据、完整本地路径、媒体、Cookie、Token 或内容哈希。
- PoC 支持当前验证组合：arm64 macOS 26.0、QQ 6.9.96（`com.tencent.qq`）、微信 4.1.10（`com.tencent.xinWeChat`）。该组合不是产品最低系统版本承诺。
- PoC 运行前需要用户明确授权 Terminal 或测试构建访问 QQ/微信本地数据与 macOS Accessibility。

---

## Scope decomposition

本计划只覆盖设计规格的“阶段 0：可行性 PoC”。以下内容必须在 PoC 得出 `GO` 后分别编写实施计划：

1. Tauri 2 + React 产品 UI；
2. macOS QQ → 微信 MVP；
3. macOS 微信 → QQ；
4. Windows 适配器；
5. iOS/Android 伴侣端；
6. Developer ID 签名、公证和更新机制。

## File map

```text
sticker-bridge/
├── .gitignore                                  # 排除构建物和本地 PoC 证据
├── Cargo.toml                                  # Rust workspace 与统一依赖
├── Cargo.lock                                  # 固定 Rust 依赖
├── rust-toolchain.toml                         # 固定 Rust 1.97.1
├── crates/
│   ├── sticker-core/
│   │   ├── Cargo.toml
│   │   ├── src/lib.rs                          # 公共导出
│   │   ├── src/model.rs                        # StickerAsset、状态与错误
│   │   └── src/fingerprint.rs                  # 媒体嗅探与指纹
│   ├── sticker-scan/
│   │   ├── Cargo.toml
│   │   ├── src/lib.rs                          # 扫描公共接口
│   │   ├── src/qq.rs                           # QQ personal_emoji/Ori 只读发现
│   │   ├── src/tree.rs                         # 通用媒体树快照
│   │   └── src/delta.rs                        # 目标前后差异与唯一匹配
│   ├── macos-ax-client/
│   │   ├── Cargo.toml
│   │   ├── src/lib.rs                          # Swift helper JSON Lines 客户端
│   │   ├── src/profile.rs                      # 微信版本适配配置
│   │   └── src/importer.rs                     # 安全导入状态机
│   ├── sticker-job/
│   │   ├── Cargo.toml
│   │   ├── src/lib.rs                          # 任务服务公共接口
│   │   ├── src/store.rs                        # SQLite 状态持久化
│   │   └── src/runner.rs                       # 批量执行与恢复
│   └── sticker-poc/
│       ├── Cargo.toml
│       └── src/main.rs                         # PoC CLI 编排与脱敏报告
├── native/macos-ax-helper/
│   ├── Package.swift
│   ├── Sources/MacAxHelper/main.swift           # JSON Lines 主循环
│   ├── Sources/MacAxKit/Protocol.swift          # 请求、响应和错误协议
│   ├── Sources/MacAxKit/AxTree.swift            # 控件树读取与脱敏
│   ├── Sources/MacAxKit/AxActions.swift         # activate、press、setValue
│   └── Tests/MacAxKitTests/SelectorTests.swift  # 纯选择器测试
├── profiles/wechat/
│   └── 4.1.10-zh-Hans.json                     # 当前微信版本候选控件语义
├── fixtures/media/
│   └── README.md                               # 说明测试媒体由命令生成
└── docs/research/
    └── poc-report-schema.md                    # 可提交报告字段与脱敏规则
```

`target/poc/` 保存实际发现报告、源/目标快照、SQLite、生成媒体与原始 AX 树，永远不提交 Git。

---

### Task 1: 固定工具链并建立可测试的 Rust workspace

**Files:**
- Create: `.gitignore`
- Create: `rust-toolchain.toml`
- Create: `Cargo.toml`
- Create: `crates/sticker-core/Cargo.toml`
- Create: `crates/sticker-core/src/lib.rs`
- Create: `crates/sticker-core/src/model.rs`
- Test: `crates/sticker-core/tests/model_state.rs`

**Interfaces:**
- Consumes: 无。
- Produces: `Platform`、`ItemState`、`StickerId`、`StickerError`，供全部后续 crate 使用。

- [ ] **Step 1: 安装并验证固定 Rust 工具链**

执行安装前必须取得用户对外部下载的批准。安装命令：

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain 1.97.1
```

重新载入 shell 后运行：

```bash
rustc --version
cargo --version
```

Expected：`rustc 1.97.1`，且 `cargo` 可执行。

- [ ] **Step 2: 写入 workspace 与忽略规则**

`.gitignore`：

```gitignore
/target/
/.DS_Store
*.xcuserstate
.swiftpm/
native/macos-ax-helper/.build/
```

`rust-toolchain.toml`：

```toml
[toolchain]
channel = "1.97.1"
profile = "minimal"
components = ["clippy", "rustfmt"]
```

根 `Cargo.toml`：

```toml
[workspace]
members = [
  "crates/sticker-core",
]
resolver = "3"

[workspace.package]
version = "0.1.0"
edition = "2024"
rust-version = "1.97"
license = "MIT OR Apache-2.0"

[workspace.dependencies]
anyhow = "1.0"
assert_cmd = "2.0"
clap = { version = "4.5", features = ["derive"] }
hex = "0.4"
image = { version = "0.25", default-features = false, features = ["gif", "png", "webp"] }
predicates = "3.1"
rusqlite = { version = "0.37", features = ["bundled"] }
serde = { version = "1.0", features = ["derive"] }
serde_json = "1.0"
sha2 = "0.10"
tempfile = "3.20"
thiserror = "2.0"
uuid = { version = "1.18", features = ["v4", "serde"] }
walkdir = "2.5"
webp-animation = "0.10"
```

- [ ] **Step 3: 写失败的状态转换测试**

`crates/sticker-core/tests/model_state.rs`：

```rust
use sticker_core::{ItemState, Platform, StickerError, StickerId};

#[test]
fn importing_must_verify_before_success() {
    assert_eq!(ItemState::Importing.next(ItemState::Verified), Err(StickerError::InvalidTransition));
    assert_eq!(ItemState::Importing.next(ItemState::Verifying), Ok(ItemState::Verifying));
    assert_eq!(ItemState::Verifying.next(ItemState::Verified), Ok(ItemState::Verified));
}

#[test]
fn unverified_does_not_retry_automatically() {
    assert_eq!(ItemState::Unverified.next(ItemState::Queued), Err(StickerError::InvalidTransition));
}

#[test]
fn identifiers_do_not_contain_account_data() {
    let id = StickerId::new();
    assert_eq!(id.to_string().len(), 36);
    assert_eq!(StickerId::parse(&id.to_string()).unwrap(), id);
    assert_eq!(Platform::Qq.bundle_id(), "com.tencent.qq");
    assert_eq!(Platform::Wechat.bundle_id(), "com.tencent.xinWeChat");
    assert_eq!(ItemState::parse(ItemState::Verifying.as_str()).unwrap(), ItemState::Verifying);
}
```

`crates/sticker-core/Cargo.toml`：

```toml
[package]
name = "sticker-core"
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true

[dependencies]
serde.workspace = true
thiserror.workspace = true
uuid.workspace = true
```

先创建能被 Cargo 识别、但尚未导出领域类型的 `crates/sticker-core/src/lib.rs`：

```rust
pub const DOMAIN_MODEL_IMPLEMENTED: bool = false;
```

运行：

```bash
cargo test -p sticker-core --test model_state
```

Expected：FAIL，错误包含 `unresolved imports sticker_core::ItemState`。

- [ ] **Step 4: 实现最小领域状态模型**

`crates/sticker-core/src/lib.rs`：

```rust
mod model;

pub use model::{ItemState, Platform, StickerError, StickerId};
```

`crates/sticker-core/src/model.rs`：

```rust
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
        allowed.then_some(target).ok_or(StickerError::InvalidTransition)
    }
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum StickerError {
    #[error("invalid migration item state transition")]
    InvalidTransition,
    #[error("unknown migration item state: {0}")]
    UnknownState(String),
}
```

- [ ] **Step 5: 验证格式、静态检查和测试**

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Expected：三条命令均退出 `0`，`model_state` 三个测试通过。

- [ ] **Step 6: 提交领域骨架**

```bash
git add .gitignore rust-toolchain.toml Cargo.toml Cargo.lock crates/sticker-core
git commit -m "feat: 建立表情迁移领域骨架"
```

---

### Task 2: 实现确定性媒体嗅探、元数据和指纹

**Files:**
- Modify: `crates/sticker-core/Cargo.toml`
- Modify: `crates/sticker-core/src/lib.rs`
- Create: `crates/sticker-core/src/fingerprint.rs`
- Test: `crates/sticker-core/tests/fingerprint.rs`

**Interfaces:**
- Consumes: `StickerError`。
- Produces: `fingerprint_bytes(bytes: &[u8]) -> Result<MediaFingerprint, FingerprintError>`、`MediaFingerprint::matches_transcoded(&self, other: &Self) -> bool`。

- [ ] **Step 1: 写失败的静态图与动图指纹测试**

测试必须在内存中生成 PNG、GIF 与动画 WebP，不读取个人文件。`crates/sticker-core/tests/fingerprint.rs`：

```rust
use image::{codecs::gif::GifEncoder, Delay, DynamicImage, Frame, ImageBuffer, ImageFormat, Rgba};
use std::io::Cursor;
use sticker_core::{fingerprint_bytes, MediaKind};
use webp_animation::prelude::Encoder;

fn png(color: [u8; 4]) -> Vec<u8> {
    let image = DynamicImage::ImageRgba8(ImageBuffer::from_pixel(16, 16, Rgba(color)));
    let mut bytes = Cursor::new(Vec::new());
    image.write_to(&mut bytes, ImageFormat::Png).unwrap();
    bytes.into_inner()
}

fn gif() -> Vec<u8> {
    let mut bytes = Vec::new();
    {
        let mut encoder = GifEncoder::new(&mut bytes);
        let first = Frame::from_parts(
            ImageBuffer::from_pixel(16, 16, Rgba([255, 0, 0, 255])),
            0,
            0,
            Delay::from_numer_denom_ms(100, 1),
        );
        let second = Frame::from_parts(
            ImageBuffer::from_pixel(16, 16, Rgba([0, 0, 255, 255])),
            0,
            0,
            Delay::from_numer_denom_ms(100, 1),
        );
        encoder.encode_frames([first, second]).unwrap();
    }
    bytes
}

fn animated_webp() -> Vec<u8> {
    let red = [255, 0, 0, 255].repeat(16 * 16);
    let blue = [0, 0, 255, 255].repeat(16 * 16);
    let mut encoder = Encoder::new((16, 16)).unwrap();
    encoder.add_frame(&red, 0).unwrap();
    encoder.add_frame(&blue, 100).unwrap();
    encoder.finalize(200).unwrap().to_vec()
}

#[test]
fn exact_hash_is_stable_and_distinguishes_content() {
    let red_a = fingerprint_bytes(&png([255, 0, 0, 255])).unwrap();
    let red_b = fingerprint_bytes(&png([255, 0, 0, 255])).unwrap();
    let blue = fingerprint_bytes(&png([0, 0, 255, 255])).unwrap();
    assert_eq!(red_a.sha256, red_b.sha256);
    assert_ne!(red_a.sha256, blue.sha256);
    assert_eq!(red_a.kind, MediaKind::Static);
}

#[test]
fn animation_fingerprint_contains_every_decoded_frame() {
    let animated = fingerprint_bytes(&gif()).unwrap();
    assert_eq!(animated.kind, MediaKind::Animated);
    assert_eq!(animated.frame_count, 2);
    assert_eq!(animated.duration_ms, 200);
    assert_eq!(animated.frame_hashes.len(), 2);
}

#[test]
fn different_solid_colors_do_not_match_after_transcoding() {
    let red = fingerprint_bytes(&png([255, 0, 0, 255])).unwrap();
    let blue = fingerprint_bytes(&png([0, 0, 255, 255])).unwrap();
    assert!(!red.matches_transcoded(&blue));
}

#[test]
fn animated_webp_uses_the_same_animation_fingerprint_model() {
    let animated = fingerprint_bytes(&animated_webp()).unwrap();
    assert_eq!(animated.format, "webp");
    assert_eq!(animated.kind, MediaKind::Animated);
    assert_eq!(animated.frame_count, 2);
    assert_eq!(animated.duration_ms, 200);
    assert_eq!(animated.frame_hashes.len(), 2);
}
```

运行：

```bash
cargo test -p sticker-core --test fingerprint
```

Expected：FAIL，错误包含 `no fingerprint_bytes in the root`。

- [ ] **Step 2: 实现无模型媒体指纹**

在 `crates/sticker-core/Cargo.toml` 增加：

```toml
hex.workspace = true
image.workspace = true
sha2.workspace = true

[dev-dependencies]
webp-animation.workspace = true
```

`crates/sticker-core/src/fingerprint.rs` 提供完整类型和算法：

```rust
use image::{AnimationDecoder, DynamicImage, GenericImageView, ImageFormat, ImageReader};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{BufReader, Cursor};
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MediaKind {
    Static,
    Animated,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaFingerprint {
    pub sha256: String,
    pub format: String,
    pub width: u32,
    pub height: u32,
    pub kind: MediaKind,
    pub frame_count: usize,
    pub duration_ms: u64,
    pub frame_hashes: Vec<u64>,
}

impl MediaFingerprint {
    pub fn matches_transcoded(&self, other: &Self) -> bool {
        if self.width != other.width || self.height != other.height || self.kind != other.kind {
            return false;
        }
        if self.kind == MediaKind::Animated && self.frame_count.abs_diff(other.frame_count) > 1 {
            return false;
        }
        self.frame_hashes.len() == other.frame_hashes.len()
            && self
                .frame_hashes
                .iter()
                .zip(&other.frame_hashes)
                .all(|(left, right)| (left ^ right).count_ones() <= 6)
    }
}

#[derive(Debug, Error)]
pub enum FingerprintError {
    #[error("unsupported or corrupt media: {0}")]
    Decode(#[from] image::ImageError),
    #[error("failed to inspect media bytes: {0}")]
    Io(#[from] std::io::Error),
    #[error("media contains no decodable frame")]
    NoFrames,
}

fn visual_hash(image: &DynamicImage) -> u64 {
    let sample = image.resize_exact(8, 6, image::imageops::FilterType::Triangle).to_rgba8();
    let gray = DynamicImage::ImageRgba8(sample.clone()).to_luma8();
    let average = gray.pixels().map(|pixel| u64::from(pixel[0])).sum::<u64>() / 48;
    let luminance_bits = gray.pixels().enumerate().fold(0_u64, |bits, (index, pixel)| {
        let bit = if u64::from(pixel[0]) >= average { 1_u64 } else { 0_u64 };
        bits | (bit << index)
    });
    let pixel_count = u64::from(sample.width()) * u64::from(sample.height());
    let (red, green, blue, alpha) = sample.pixels().fold((0_u64, 0_u64, 0_u64, 0_u64), |sum, pixel| {
        (
            sum.0 + u64::from(pixel[0]),
            sum.1 + u64::from(pixel[1]),
            sum.2 + u64::from(pixel[2]),
            sum.3 + u64::from(pixel[3]),
        )
    });
    let quantize = |sum: u64| ((sum / pixel_count) >> 3) & 0x1f;
    let color_bits = quantize(red)
        | (quantize(green) << 5)
        | (quantize(blue) << 10)
        | (u64::from(alpha / pixel_count < 250) << 15);
    luminance_bits | (color_bits << 48)
}

fn format_name(format: ImageFormat) -> String {
    format.extensions_str().first().copied().unwrap_or("unknown").to_owned()
}

pub fn fingerprint_bytes(bytes: &[u8]) -> Result<MediaFingerprint, FingerprintError> {
    let sha256 = hex::encode(Sha256::digest(bytes));
    let reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let format = reader.format().ok_or(FingerprintError::NoFrames)?;

    if matches!(format, ImageFormat::Gif | ImageFormat::WebP) {
        let frames = match format {
            ImageFormat::Gif => image::codecs::gif::GifDecoder::new(BufReader::new(Cursor::new(bytes)))?
                .into_frames()
                .collect_frames()?,
            ImageFormat::WebP => image::codecs::webp::WebPDecoder::new(BufReader::new(Cursor::new(bytes)))?
                .into_frames()
                .collect_frames()?,
            _ => unreachable!("format checked above"),
        };
        let first = frames.first().ok_or(FingerprintError::NoFrames)?;
        let (width, height) = first.buffer().dimensions();
        let duration_ms = frames
            .iter()
            .map(|frame| {
                let (numerator, denominator) = frame.delay().numer_denom_ms();
                u64::from(numerator) / u64::from(denominator.max(1))
            })
            .sum();
        let frame_hashes = frames
            .iter()
            .map(|frame| visual_hash(&DynamicImage::ImageRgba8(frame.buffer().clone())))
            .collect();
        return Ok(MediaFingerprint {
            sha256,
            format: format_name(format),
            width,
            height,
            kind: MediaKind::Animated,
            frame_count: frames.len(),
            duration_ms,
            frame_hashes,
        });
    }

    let decoded = reader.decode()?;
    let (width, height) = decoded.dimensions();
    Ok(MediaFingerprint {
        sha256,
        format: format_name(format),
        width,
        height,
        kind: MediaKind::Static,
        frame_count: 1,
        duration_ms: 0,
        frame_hashes: vec![visual_hash(&decoded)],
    })
}
```

在 `crates/sticker-core/src/lib.rs` 增加：

```rust
mod fingerprint;
pub use fingerprint::{fingerprint_bytes, FingerprintError, MediaFingerprint, MediaKind};
```

- [ ] **Step 3: 运行测试并修正仅限编译/API 差异**

```bash
cargo test -p sticker-core --test fingerprint
cargo clippy -p sticker-core --all-targets -- -D warnings
```

Expected：四个指纹测试通过，Clippy 退出 `0`。如果 `image 0.25` 的具体 API 与计划片段存在编译差异，只允许做保持函数签名和测试语义不变的机械调整。

- [ ] **Step 4: 提交媒体指纹**

```bash
git add Cargo.toml Cargo.lock crates/sticker-core
git commit -m "feat: 添加确定性表情指纹"
```

---

### Task 3: 只读发现并扫描 QQ 个人收藏

**Files:**
- Create: `crates/sticker-scan/Cargo.toml`
- Create: `crates/sticker-scan/src/lib.rs`
- Create: `crates/sticker-scan/src/qq.rs`
- Create: `crates/sticker-scan/src/tree.rs`
- Test: `crates/sticker-scan/tests/qq_scan.rs`

**Interfaces:**
- Consumes: `fingerprint_bytes`、`MediaFingerprint`。
- Produces: `discover_qq_personal_emoji(root: &Path) -> Result<PathBuf, ScanError>`、`scan_media_tree(root: &Path) -> Result<Vec<ScannedAsset>, ScanError>`。

- [ ] **Step 1: 写失败的 QQ 目录发现和只读测试**

`crates/sticker-scan/tests/qq_scan.rs`：

```rust
use image::{DynamicImage, ImageBuffer, ImageFormat, Rgba};
use std::{fs, io::Cursor};
use sticker_scan::{discover_qq_personal_emoji, scan_media_tree};
use tempfile::tempdir;

fn write_png(path: &std::path::Path) {
    let image = DynamicImage::ImageRgba8(ImageBuffer::from_pixel(8, 8, Rgba([1, 2, 3, 255])));
    let mut bytes = Cursor::new(Vec::new());
    image.write_to(&mut bytes, ImageFormat::Png).unwrap();
    fs::write(path, bytes.into_inner()).unwrap();
}

#[test]
fn finds_ori_below_personal_emoji_without_account_assumptions() {
    let root = tempdir().unwrap();
    let ori = root.path().join("opaque-account/nt_data/Emoji/personal_emoji/Ori");
    fs::create_dir_all(&ori).unwrap();
    assert_eq!(discover_qq_personal_emoji(root.path()).unwrap(), ori);
}

#[test]
fn scan_is_read_only_and_ignores_non_media() {
    let root = tempdir().unwrap();
    write_png(&root.path().join("emoji-without-extension"));
    fs::write(root.path().join("notes.txt"), b"not-media").unwrap();
    let before = fs::metadata(root.path().join("emoji-without-extension")).unwrap().modified().unwrap();
    let assets = scan_media_tree(root.path()).unwrap();
    let after = fs::metadata(root.path().join("emoji-without-extension")).unwrap().modified().unwrap();
    assert_eq!(assets.len(), 1);
    assert_eq!(before, after);
    assert!(!assets[0].relative_path.is_absolute());
}
```

运行：

```bash
cargo test -p sticker-scan --test qq_scan
```

Expected：FAIL，因为 `sticker-scan` 尚不存在。

- [ ] **Step 2: 实现只读扫描公共类型**

`crates/sticker-scan/Cargo.toml`：

```toml
[package]
name = "sticker-scan"
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true

[dependencies]
serde.workspace = true
sticker-core = { path = "../sticker-core" }
thiserror.workspace = true
walkdir.workspace = true

[dev-dependencies]
image.workspace = true
tempfile.workspace = true
```

同时把根 `Cargo.toml` 的 workspace members 改为：

```toml
members = [
  "crates/sticker-core",
  "crates/sticker-scan",
]
```

`crates/sticker-scan/src/lib.rs`：

```rust
mod qq;
mod tree;

pub use qq::discover_qq_personal_emoji;
pub use tree::{scan_media_tree, ScanError, ScannedAsset};
```

`crates/sticker-scan/src/tree.rs`：

```rust
use serde::{Deserialize, Serialize};
use std::{fs, path::{Path, PathBuf}};
use sticker_core::{fingerprint_bytes, MediaFingerprint};
use thiserror::Error;
use walkdir::WalkDir;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScannedAsset {
    pub relative_path: PathBuf,
    pub fingerprint: MediaFingerprint,
}

#[derive(Debug, Error)]
pub enum ScanError {
    #[error("expected exactly one QQ personal_emoji/Ori directory, found {0}")]
    AmbiguousQqRoots(usize),
    #[error("failed to read media: {0}")]
    Io(#[from] std::io::Error),
    #[error("walk failed: {0}")]
    Walk(#[from] walkdir::Error),
}

pub fn scan_media_tree(root: &Path) -> Result<Vec<ScannedAsset>, ScanError> {
    let mut assets = Vec::new();
    for entry in WalkDir::new(root).follow_links(false) {
        let entry = entry?;
        if !entry.file_type().is_file() {
            continue;
        }
        let bytes = fs::read(entry.path())?;
        let Ok(fingerprint) = fingerprint_bytes(&bytes) else {
            continue;
        };
        let relative_path = entry.path().strip_prefix(root).unwrap_or(entry.path()).to_path_buf();
        assets.push(ScannedAsset { relative_path, fingerprint });
    }
    assets.sort_by(|left, right| left.relative_path.cmp(&right.relative_path));
    Ok(assets)
}
```

`crates/sticker-scan/src/qq.rs`：

```rust
use crate::ScanError;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

pub fn discover_qq_personal_emoji(root: &Path) -> Result<PathBuf, ScanError> {
    let matches: Vec<PathBuf> = WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_dir() && entry.file_name() == "Ori")
        .filter(|entry| {
            entry
                .path()
                .parent()
                .and_then(Path::file_name)
                .is_some_and(|name| name == "personal_emoji")
        })
        .map(|entry| entry.into_path())
        .collect();
    match matches.as_slice() {
        [only] => Ok(only.clone()),
        many => Err(ScanError::AmbiguousQqRoots(many.len())),
    }
}
```

- [ ] **Step 3: 验证夹具与只读行为**

```bash
cargo test -p sticker-scan --test qq_scan
cargo clippy -p sticker-scan --all-targets -- -D warnings
```

Expected：两个测试通过，扫描前后文件修改时间一致。

- [ ] **Step 4: 加入真实 QQ 只读发现命令的验收要求**

真实运行时固定使用：

```bash
STICKER_QQ_ROOT="$HOME/Library/Containers/com.tencent.qq/Data"
cargo run -p sticker-poc -- qq-scan --root "$STICKER_QQ_ROOT" --output target/poc/qq-snapshot.json
```

该命令由 Task 7 接入 CLI。验收时必须人工比较 QQ 可见个人收藏数量和 `valid_media_count`；数量不一致或抽样缩略图不匹配即判定源解析硬门槛失败。原始路径只存在于 `target/poc/qq-snapshot.json`，不可提交。

- [ ] **Step 5: 提交 QQ 只读扫描器**

```bash
git add Cargo.toml Cargo.lock crates/sticker-scan
git commit -m "feat: 添加 QQ 收藏只读扫描器"
```

---

### Task 4: 实现微信目录前后快照与唯一差异验证

**Files:**
- Modify: `crates/sticker-scan/src/lib.rs`
- Create: `crates/sticker-scan/src/delta.rs`
- Test: `crates/sticker-scan/tests/delta_verify.rs`

**Interfaces:**
- Consumes: `ScannedAsset`、`MediaFingerprint::matches_transcoded`。
- Produces: `verify_added_asset(before: &[ScannedAsset], after: &[ScannedAsset], expected: &MediaFingerprint) -> VerifyOutcome`。

- [ ] **Step 1: 写失败的严格匹配、转码匹配和歧义测试**

`crates/sticker-scan/tests/delta_verify.rs`：

```rust
use std::path::PathBuf;
use sticker_core::{MediaFingerprint, MediaKind};
use sticker_scan::{verify_added_asset, ScannedAsset, VerifyOutcome};

fn asset(path: &str, sha: &str, frame_hash: u64) -> ScannedAsset {
    ScannedAsset {
        relative_path: PathBuf::from(path),
        fingerprint: MediaFingerprint {
            sha256: sha.to_owned(),
            format: "png".to_owned(),
            width: 64,
            height: 64,
            kind: MediaKind::Static,
            frame_count: 1,
            duration_ms: 0,
            frame_hashes: vec![frame_hash],
        },
    }
}

#[test]
fn one_new_exact_hash_is_verified() {
    let expected = asset("source", "abc", 7).fingerprint;
    let outcome = verify_added_asset(&[], &[asset("new", "abc", 7)], &expected);
    assert_eq!(outcome, VerifyOutcome::Verified { relative_path: PathBuf::from("new") });
}

#[test]
fn multiple_equivalent_candidates_are_unverified() {
    let expected = asset("source", "abc", 7).fingerprint;
    let after = [asset("one", "x", 7), asset("two", "y", 7)];
    assert_eq!(verify_added_asset(&[], &after, &expected), VerifyOutcome::Ambiguous { candidates: 2 });
}

#[test]
fn existing_target_item_is_not_counted_as_new() {
    let expected = asset("source", "abc", 7).fingerprint;
    let existing = asset("old", "abc", 7);
    assert_eq!(verify_added_asset(&[existing.clone()], &[existing], &expected), VerifyOutcome::Missing);
}
```

运行：

```bash
cargo test -p sticker-scan --test delta_verify
```

Expected：FAIL，错误包含 `no verify_added_asset in the root`。

- [ ] **Step 2: 实现只比较新增文件的唯一验证**

`crates/sticker-scan/src/delta.rs`：

```rust
use crate::ScannedAsset;
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, path::PathBuf};
use sticker_core::MediaFingerprint;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum VerifyOutcome {
    Verified { relative_path: PathBuf },
    Missing,
    Ambiguous { candidates: usize },
}

pub fn verify_added_asset(
    before: &[ScannedAsset],
    after: &[ScannedAsset],
    expected: &MediaFingerprint,
) -> VerifyOutcome {
    let old_paths: HashSet<&PathBuf> = before.iter().map(|asset| &asset.relative_path).collect();
    let candidates: Vec<&ScannedAsset> = after
        .iter()
        .filter(|asset| !old_paths.contains(&asset.relative_path))
        .filter(|asset| {
            asset.fingerprint.sha256 == expected.sha256
                || expected.matches_transcoded(&asset.fingerprint)
        })
        .collect();
    match candidates.as_slice() {
        [only] => VerifyOutcome::Verified { relative_path: only.relative_path.clone() },
        [] => VerifyOutcome::Missing,
        many => VerifyOutcome::Ambiguous { candidates: many.len() },
    }
}
```

在 `crates/sticker-scan/src/lib.rs` 增加：

```rust
mod delta;
pub use delta::{verify_added_asset, VerifyOutcome};
```

- [ ] **Step 3: 运行验证测试**

```bash
cargo test -p sticker-scan --test delta_verify
cargo test -p sticker-scan
```

Expected：三个差异验证测试及 Task 3 测试全部通过。

- [ ] **Step 4: 提交目标差异验证**

```bash
git add crates/sticker-scan
git commit -m "feat: 添加目标收藏差异验证"
```

---

### Task 5: 实现最薄 macOS Accessibility helper

**Files:**
- Create: `native/macos-ax-helper/Package.swift`
- Create: `native/macos-ax-helper/Sources/MacAxKit/Protocol.swift`
- Create: `native/macos-ax-helper/Sources/MacAxKit/AxTree.swift`
- Create: `native/macos-ax-helper/Sources/MacAxKit/AxActions.swift`
- Create: `native/macos-ax-helper/Sources/MacAxHelper/main.swift`
- Test: `native/macos-ax-helper/Tests/MacAxKitTests/SelectorTests.swift`

**Interfaces:**
- Consumes: 一行一个 UTF-8 JSON 请求。
- Produces: 一行一个 `AxResponse` JSON；命令为 `permission`、`frontmost`、`snapshot`、`activate`、`press`、`setValue`，错误不包含用户输入值或完整文件路径。

- [ ] **Step 1: 创建 Swift package 并写失败的纯选择器测试**

`Package.swift`：

```swift
// swift-tools-version: 6.2
import PackageDescription

let package = Package(
    name: "macos-ax-helper",
    platforms: [.macOS(.v14)],
    products: [
        .library(name: "MacAxKit", targets: ["MacAxKit"]),
        .executable(name: "macos-ax-helper", targets: ["MacAxHelper"]),
    ],
    targets: [
        .target(name: "MacAxKit"),
        .executableTarget(name: "MacAxHelper", dependencies: ["MacAxKit"]),
        .testTarget(name: "MacAxKitTests", dependencies: ["MacAxKit"]),
    ]
)
```

`Tests/MacAxKitTests/SelectorTests.swift`：

```swift
import Testing
@testable import MacAxKit

@Test func selectorRequiresRoleAndOneSemanticLabel() {
    let selector = AxSelector(role: "AXButton", labels: ["添加", "Add"])
    #expect(selector.matches(role: "AXButton", title: "添加", description: nil))
    #expect(selector.matches(role: "AXButton", title: nil, description: "Add"))
    #expect(!selector.matches(role: "AXTextField", title: "添加", description: nil))
    #expect(!selector.matches(role: "AXButton", title: "删除", description: nil))
}
```

运行：

```bash
swift test --package-path native/macos-ax-helper
```

Expected：FAIL，错误包含 `cannot find 'AxSelector' in scope`。

- [ ] **Step 2: 定义稳定 JSON 协议与选择器**

`Sources/MacAxKit/Protocol.swift` 定义：

```swift
import Foundation

public struct AxSelector: Codable, Sendable, Equatable {
    public let role: String
    public let labels: [String]

    public init(role: String, labels: [String]) {
        self.role = role
        self.labels = labels
    }

    public func matches(role: String?, title: String?, description: String?) -> Bool {
        guard role == self.role else { return false }
        let values = [title, description].compactMap { $0 }
        return labels.contains { label in values.contains(label) }
    }
}

public enum AxCommand: Codable, Sendable {
    case permission(prompt: Bool)
    case frontmost(bundleId: String)
    case snapshot(bundleId: String, maxDepth: Int)
    case activate(bundleId: String)
    case press(bundleId: String, selector: AxSelector)
    case setValue(bundleId: String, selector: AxSelector, value: String)
}

public struct AxNode: Codable, Sendable, Equatable {
    public let role: String?
    public let title: String?
    public let description: String?
    public let enabled: Bool?
    public let children: [AxNode]
}

public struct AxResponse: Codable, Sendable {
    public let ok: Bool
    public let errorCode: String?
    public let message: String?
    public let trusted: Bool?
    public let frontmost: Bool?
    public let tree: AxNode?
}
```

Swift 对带关联值 enum 的自动 `Codable` 表达作为本 helper 的唯一线协议，Rust 端按其生成的 `{ "permission": { "prompt": true } }` 形式序列化。

- [ ] **Step 3: 实现控件树读取和确定性动作**

`AxTree.swift` 必须提供以下完整接口：

```swift
import ApplicationServices
import Foundation

public enum AxFailure: Error {
    case applicationNotRunning
    case attributeReadFailed(String)
    case selectorMissing
    case selectorAmbiguous(Int)
    case actionFailed(String)
}

public func applicationElement(bundleId: String) throws -> AXUIElement
public func snapshot(element: AXUIElement, depth: Int, maxDepth: Int) -> AxNode
public func findAll(root: AXUIElement, selector: AxSelector, maxDepth: Int) -> [AXUIElement]
```

实现要求：

- 使用 `NSRunningApplication.runningApplications(withBundleIdentifier:)`，且必须恰好找到一个目标进程；
- 使用 `AXUIElementCreateApplication(pid)` 创建根元素；
- 只读取 `kAXRoleAttribute`、`kAXTitleAttribute`、`kAXDescriptionAttribute`、`kAXEnabledAttribute`、`kAXChildrenAttribute`；
- 深度超过 `maxDepth` 时返回空 `children`；
- 不读取文本框值，避免快照包含聊天内容或文件路径；
- `findAll` 按深度优先顺序返回匹配项，不缓存 `AXUIElement`。

`AxActions.swift` 必须提供：

```swift
import AppKit
import ApplicationServices
import Foundation

public func accessibilityTrusted(prompt: Bool) -> Bool {
    let options = [kAXTrustedCheckOptionPrompt.takeUnretainedValue() as String: prompt] as CFDictionary
    return AXIsProcessTrustedWithOptions(options)
}

public func isFrontmost(bundleId: String) -> Bool {
    NSWorkspace.shared.frontmostApplication?.bundleIdentifier == bundleId
}

public func activate(bundleId: String) throws {
    guard let app = NSRunningApplication.runningApplications(withBundleIdentifier: bundleId).only else {
        throw AxFailure.applicationNotRunning
    }
    app.activate(options: [.activateAllWindows])
}

public func press(bundleId: String, selector: AxSelector) throws {
    let matches = findAll(root: try applicationElement(bundleId: bundleId), selector: selector, maxDepth: 12)
    guard matches.count == 1 else {
        throw matches.isEmpty ? AxFailure.selectorMissing : AxFailure.selectorAmbiguous(matches.count)
    }
    let result = AXUIElementPerformAction(matches[0], kAXPressAction as CFString)
    guard result == .success else { throw AxFailure.actionFailed("AXPress:\(result.rawValue)") }
}

public func setValue(bundleId: String, selector: AxSelector, value: String) throws {
    let matches = findAll(root: try applicationElement(bundleId: bundleId), selector: selector, maxDepth: 12)
    guard matches.count == 1 else {
        throw matches.isEmpty ? AxFailure.selectorMissing : AxFailure.selectorAmbiguous(matches.count)
    }
    let result = AXUIElementSetAttributeValue(matches[0], kAXValueAttribute as CFString, value as CFString)
    guard result == .success else { throw AxFailure.actionFailed("AXValue:\(result.rawValue)") }
}

private extension Array {
    var only: Element? { count == 1 ? self[0] : nil }
}
```

如果 Swift 6.2 对 `activate` 选项名称产生编译差异，只做不改变接口和行为的机械修正。

- [ ] **Step 4: 实现逐行 JSON 主循环与脱敏错误**

`main.swift` 逐行读取 stdin、解码 `AxCommand`、执行并把 `AxResponse` 编码到 stdout。错误响应只允许以下 `errorCode`：

```text
PermissionDenied
ApplicationNotRunning
NotFrontmost
SelectorMissing
SelectorAmbiguous
ActionFailed
InvalidRequest
```

`message` 只写固定错误描述和 AX 错误数字，不回显 `setValue.value`。单个请求失败后 helper 继续处理下一行。

`frontmost` 命令比较 `NSWorkspace.shared.frontmostApplication?.bundleIdentifier`，并通过 `AxResponse.frontmost` 返回布尔值；Rust `require_frontmost` 只接受 `true`，否则返回 `TargetUiMismatch`。

- [ ] **Step 5: 运行 Swift 测试和构建**

```bash
swift test --package-path native/macos-ax-helper
swift build -c release --package-path native/macos-ax-helper
```

Expected：选择器测试通过，release helper 生成于 `native/macos-ax-helper/.build/release/macos-ax-helper`。

- [ ] **Step 6: 人工验证权限与脱敏快照**

在微信测试账号已登录时运行：

```bash
printf '%s\n' '{"permission":{"prompt":true}}' '{"snapshot":{"bundleId":"com.tencent.xinWeChat","maxDepth":4}}' | native/macos-ax-helper/.build/release/macos-ax-helper
```

Expected：授权后两行响应均为 `"ok":true`；快照只包含角色、标题、描述、启用状态和子节点，不包含聊天文本、账号或文件路径。原始输出仅保存到 `target/poc/`。

- [ ] **Step 7: 提交 macOS helper**

```bash
git add native/macos-ax-helper
git commit -m "feat: 添加 macOS 可访问性助手"
```

---

### Task 6: 实现版本化微信导入配置与安全状态机

**Files:**
- Create: `crates/macos-ax-client/Cargo.toml`
- Create: `crates/macos-ax-client/src/lib.rs`
- Create: `crates/macos-ax-client/src/profile.rs`
- Create: `crates/macos-ax-client/src/importer.rs`
- Create: `profiles/wechat/4.1.10-zh-Hans.json`
- Test: `crates/macos-ax-client/tests/importer_state.rs`

**Interfaces:**
- Consumes: Swift helper JSON Lines 协议、待导入媒体绝对路径。
- Produces: `AxClient`、`WeChatProfile`、`import_one(automation: &mut impl Automation, profile: &WeChatProfile, media_path: &Path) -> Result<(), ImportError>`。

- [ ] **Step 1: 写失败的安全状态机测试**

测试使用内存 fake，不操作微信：

```rust
use macos_ax_client::{import_one, Automation, ImportError, Selector, WeChatProfile};
use std::{collections::VecDeque, path::Path};

struct FakeAutomation {
    events: VecDeque<&'static str>,
}

impl Automation for FakeAutomation {
    fn require_frontmost(&mut self, _: &str) -> Result<(), ImportError> { self.expect("frontmost") }
    fn require_unique(&mut self, _: &str, _: &Selector) -> Result<(), ImportError> { self.expect("unique") }
    fn press(&mut self, _: &str, _: &Selector) -> Result<(), ImportError> { self.expect("press") }
    fn set_value(&mut self, _: &str, _: &Selector, _: &str) -> Result<(), ImportError> { self.expect("set") }
    fn wait_unique(&mut self, _: &str, _: &Selector, _: u64) -> Result<(), ImportError> { self.expect("wait") }
    fn wait_absent(&mut self, _: &str, _: &Selector, _: u64) -> Result<(), ImportError> { self.expect("absent") }
}

impl FakeAutomation {
    fn expect(&mut self, name: &'static str) -> Result<(), ImportError> {
        (self.events.pop_front() == Some(name)).then_some(()).ok_or(ImportError::UiMismatch)
    }
}

#[test]
fn imports_only_after_every_expected_ui_transition() {
    let mut fake = FakeAutomation { events: VecDeque::from([
        "frontmost", "unique", "press", "wait", "set", "press", "wait", "press", "absent", "wait",
    ]) };
    import_one(&mut fake, &profile(), Path::new("/private/tmp/sticker.png")).unwrap();
    assert!(fake.events.is_empty());
}

#[test]
fn missing_expected_transition_stops_before_next_action() {
    let mut fake = FakeAutomation { events: VecDeque::from(["frontmost", "wrong"]) };
    assert_eq!(
        import_one(&mut fake, &profile(), Path::new("/private/tmp/sticker.png")),
        Err(ImportError::UiMismatch),
    );
}

fn profile() -> WeChatProfile {
    let selector = || Selector { role: "AXButton".to_owned(), labels: vec!["test".to_owned()] };
    WeChatProfile {
        bundle_id: "com.tencent.xinWeChat".to_owned(),
        version: "4.1.10".to_owned(),
        locale: "zh-Hans".to_owned(),
        ready_marker: Selector { role: "AXWindow".to_owned(), labels: vec!["test".to_owned()] },
        add_button: selector(),
        file_field: Selector { role: "AXTextField".to_owned(), labels: vec!["test".to_owned()] },
        open_button: selector(),
        confirm_button: selector(),
        completion_marker: Selector { role: "AXWindow".to_owned(), labels: vec!["test".to_owned()] },
        step_timeout_ms: 5_000,
    }
}
```

运行：

```bash
cargo test -p macos-ax-client --test importer_state
```

Expected：FAIL，因为 crate 尚不存在。

- [ ] **Step 2: 定义配置和自动化接口**

`crates/macos-ax-client/Cargo.toml`：

```toml
[package]
name = "macos-ax-client"
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true

[dependencies]
serde.workspace = true
serde_json.workspace = true
thiserror.workspace = true
```

把根 `Cargo.toml` 的 workspace members 改为：

```toml
members = [
  "crates/sticker-core",
  "crates/sticker-scan",
  "crates/macos-ax-client",
]
```

`WeChatProfile` 固定包含：

```rust
#[derive(Debug, Clone, serde::Deserialize)]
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

#[derive(Debug, Clone, serde::Deserialize)]
pub struct Selector {
    pub role: String,
    pub labels: Vec<String>,
}
```

`Automation` trait 使用测试中展示的六个方法，不暴露任意脚本执行能力。`ImportError` 派生 `Debug`、`PartialEq`、`Eq`，并只包含 `UiMismatch`、`PermissionDenied`、`TargetClosed`、`TimedOut`、`InvalidMediaPath` 和 `Protocol`。

- [ ] **Step 3: 实现导入状态机**

`import_one` 严格按以下顺序调用接口：

```rust
pub fn import_one(
    automation: &mut impl Automation,
    profile: &WeChatProfile,
    media_path: &Path,
) -> Result<(), ImportError> {
    let media = media_path.to_str().ok_or(ImportError::InvalidMediaPath)?;
    automation.require_frontmost(&profile.bundle_id)?;
    automation.require_unique(&profile.bundle_id, &profile.ready_marker)?;
    automation.press(&profile.bundle_id, &profile.add_button)?;
    automation.wait_unique(&profile.bundle_id, &profile.file_field, profile.step_timeout_ms)?;
    automation.set_value(&profile.bundle_id, &profile.file_field, media)?;
    automation.press(&profile.bundle_id, &profile.open_button)?;
    automation.wait_unique(&profile.bundle_id, &profile.confirm_button, profile.step_timeout_ms)?;
    automation.press(&profile.bundle_id, &profile.confirm_button)?;
    automation.wait_absent(&profile.bundle_id, &profile.confirm_button, profile.step_timeout_ms)?;
    automation.wait_unique(&profile.bundle_id, &profile.completion_marker, profile.step_timeout_ms)?;
    Ok(())
}
```

`AxClient` 在每个 `press`、`set_value`、`wait_unique` 和 `wait_absent` 调用前重新检查微信仍为前台；两个 wait 方法每 100ms 重新读取控件树，最长等待配置中的 5 秒，不使用固定 sleep 代表成功。确认按钮消失并重新唯一定位表情管理窗口后，导入动作才算结束，但仍需目标侧数据验证才能进入 `Verified`。

- [ ] **Step 4: 写当前版本候选语义配置**

`profiles/wechat/4.1.10-zh-Hans.json`：

```json
{
  "bundle_id": "com.tencent.xinWeChat",
  "version": "4.1.10",
  "locale": "zh-Hans",
  "ready_marker": { "role": "AXWindow", "labels": ["表情管理", "Manage Stickers"] },
  "add_button": { "role": "AXButton", "labels": ["添加", "Add"] },
  "file_field": { "role": "AXTextField", "labels": ["名称", "Name"] },
  "open_button": { "role": "AXButton", "labels": ["打开", "Open"] },
  "confirm_button": { "role": "AXButton", "labels": ["添加", "Add", "完成", "Done"] },
  "completion_marker": { "role": "AXWindow", "labels": ["表情管理", "Manage Stickers"] },
  "step_timeout_ms": 5000
}
```

该文件是需要通过实时控件树验证的候选配置，不是发布白名单。运行 `profile-check` 时每个 selector 必须恰好匹配一个控件；任何 selector 缺失或多义都返回 `UnsupportedClientVersion`，不得继续导入。

- [ ] **Step 5: 运行 fake 测试与实时 profile-check**

```bash
cargo test -p macos-ax-client --test importer_state
cargo run -p sticker-poc -- profile-check --profile profiles/wechat/4.1.10-zh-Hans.json
```

Expected：fake 测试通过。实时检查只有在用户已手动打开微信“表情管理”页面、文件选择器出现时才分阶段检查相应 selector；每阶段输出匹配数。若微信控件不暴露稳定 role/label，则记录 `NO-GO: TargetUiMismatch`，停止 Task 7 的真实导入，不改用固定坐标。

- [ ] **Step 6: 提交安全导入状态机**

```bash
git add Cargo.toml Cargo.lock crates/macos-ax-client profiles/wechat
git commit -m "feat: 添加微信安全导入状态机"
```

---

### Task 7: 实现 SQLite 批任务、CLI 和中断恢复

**Files:**
- Create: `crates/sticker-job/Cargo.toml`
- Create: `crates/sticker-job/src/lib.rs`
- Create: `crates/sticker-job/src/store.rs`
- Create: `crates/sticker-job/src/runner.rs`
- Create: `crates/sticker-poc/Cargo.toml`
- Create: `crates/sticker-poc/src/main.rs`
- Test: `crates/sticker-job/tests/recovery.rs`
- Test: `crates/sticker-poc/tests/cli.rs`

**Interfaces:**
- Consumes: QQ/微信扫描、`import_one`、`verify_added_asset`。
- Produces: `JobStore`、`JobRunner` 和命令 `generate-fixtures`、`preflight-fixtures`、`qq-scan`、`wechat-snapshot`、`profile-check`、`run-batch`、`resume`、`report`。

- [ ] **Step 1: 写失败的中断恢复测试**

`recovery.rs` 必须证明中断于 `Importing` 的项目先变成 `Verifying`，不会直接再次调用导入器：

```rust
use sticker_core::ItemState;
use sticker_job::JobStore;
use tempfile::tempdir;

#[test]
fn interrupted_import_resumes_at_verification() {
    let temp = tempdir().unwrap();
    let store = JobStore::open(&temp.path().join("job.sqlite3")).unwrap();
    let item = store
        .create_item("source-sha", "/private/tmp/staged.png", ItemState::Queued)
        .unwrap();
    store
        .mark_import_started(item, "/private/tmp/before.json")
        .unwrap();
    let recovered = store.recover_item(item).unwrap();
    assert_eq!(recovered.state, ItemState::Verifying);
    assert_eq!(recovered.import_attempts, 1);
    assert_eq!(recovered.before_snapshot_path.as_deref(), Some("/private/tmp/before.json"));
}
```

运行：

```bash
cargo test -p sticker-job --test recovery
```

Expected：FAIL，因为 crate 尚不存在。

- [ ] **Step 2: 创建 SQLite schema 与事务方法**

`crates/sticker-job/Cargo.toml`：

```toml
[package]
name = "sticker-job"
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true

[dependencies]
macos-ax-client = { path = "../macos-ax-client" }
rusqlite.workspace = true
sticker-core = { path = "../sticker-core" }
sticker-scan = { path = "../sticker-scan" }
thiserror.workspace = true

[dev-dependencies]
tempfile.workspace = true
```

`crates/sticker-poc/Cargo.toml`：

```toml
[package]
name = "sticker-poc"
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true

[dependencies]
anyhow.workspace = true
clap.workspace = true
image.workspace = true
macos-ax-client = { path = "../macos-ax-client" }
serde.workspace = true
serde_json.workspace = true
sticker-core = { path = "../sticker-core" }
sticker-job = { path = "../sticker-job" }
sticker-scan = { path = "../sticker-scan" }

[dev-dependencies]
assert_cmd.workspace = true
predicates.workspace = true
tempfile.workspace = true
```

根 workspace members 最终改为：

```toml
members = [
  "crates/sticker-core",
  "crates/sticker-scan",
  "crates/macos-ax-client",
  "crates/sticker-job",
  "crates/sticker-poc",
]
```

`JobStore::open` 在单个事务中建立：

```sql
CREATE TABLE IF NOT EXISTS migration_item (
  id TEXT PRIMARY KEY,
  source_sha256 TEXT NOT NULL,
  staged_path TEXT NOT NULL,
  state TEXT NOT NULL,
  import_attempts INTEGER NOT NULL DEFAULT 0,
  before_snapshot_path TEXT,
  verify_outcome TEXT,
  updated_at_unix_ms INTEGER NOT NULL
);
CREATE UNIQUE INDEX IF NOT EXISTS migration_item_idempotency
ON migration_item(source_sha256, staged_path);
```

状态更新 API：

```rust
pub fn transition(&self, id: StickerId, expected: ItemState, target: ItemState) -> Result<(), JobError>
pub fn create_item(&self, source_sha256: &str, staged_path: &str, state: ItemState) -> Result<StickerId, JobError>
pub fn mark_import_started(&self, id: StickerId, before_snapshot_path: &str) -> Result<(), JobError>
pub fn recover_item(&self, id: StickerId) -> Result<StoredItem, JobError>
pub fn pending_items(&self) -> Result<Vec<StoredItem>, JobError>
```

`StoredItem` 包含 `id: StickerId`、`source_sha256: String`、`staged_path: String`、`state: ItemState`、`import_attempts: u32`、`before_snapshot_path: Option<String>` 和 `verify_outcome: Option<String>`。每个方法使用 SQLite 事务和 `WHERE state = ?` 乐观条件；影响行数不是 `1` 时返回 `ConcurrentStateChange`。

- [ ] **Step 3: 实现批量 runner 的安全顺序**

每个项目必须执行：

```text
抓取目标 before 快照
把 before 快照原子写入项目并执行 Queued -> Importing
执行 import_one
Importing -> Verifying
抓取目标 after 快照
verify_added_asset
Verifying -> Verified | Unverified
```

before 快照必须先成功写到 `target/poc/snapshots/`，再在同一 SQLite 事务中记录路径、增加 `import_attempts` 并进入 `Importing`。`--stop-after N` 是测试专用故障注入：在第 N 项写入 `Importing` 后正常退出，下一次 `resume` 必须使用已记录的 before 快照先执行验证。

连续三个 `TargetUiMismatch` 后 runner 返回 `BatchPaused`；不会处理余下项目。

- [ ] **Step 4: 实现 PoC CLI 参数**

`sticker-poc` 使用以下稳定命令：

```text
sticker-poc generate-fixtures --output target/poc/generated --valid-count 30
sticker-poc preflight-fixtures --input target/poc/generated
sticker-poc qq-scan --root "$HOME/Library/Containers/com.tencent.qq/Data" --output target/poc/qq-snapshot.json
sticker-poc wechat-snapshot --root "$HOME/Library/Containers/com.tencent.xinWeChat/Data" --output target/poc/wechat-before.json
sticker-poc profile-check --profile profiles/wechat/4.1.10-zh-Hans.json
sticker-poc run-batch --qq-root "$HOME/Library/Containers/com.tencent.qq/Data" --source-snapshot target/poc/qq-snapshot.json --wechat-root "$HOME/Library/Containers/com.tencent.xinWeChat/Data" --profile profiles/wechat/4.1.10-zh-Hans.json --db target/poc/job.sqlite3
sticker-poc resume --qq-root "$HOME/Library/Containers/com.tencent.qq/Data" --wechat-root "$HOME/Library/Containers/com.tencent.xinWeChat/Data" --profile profiles/wechat/4.1.10-zh-Hans.json --db target/poc/job.sqlite3
sticker-poc report --db target/poc/job.sqlite3 --output target/poc/report.md
```

所有命令拒绝把输出写到仓库中除 `target/poc/` 之外的位置，除非 `report` 同时传入 `--sanitized`；默认 JSON 日志不得输出绝对路径和完整哈希。

- [ ] **Step 5: 实现程序生成测试集**

`generate-fixtures --valid-count 30` 固定生成 34 个输入：

- 10 个不透明 PNG；
- 6 个透明 PNG；
- 6 个两帧 GIF；
- 4 个两帧动画 WebP；
- 4 个静态 WebP；
- 以上合计 30 个可导入的唯一有效表情；
- 1 个与首个 PNG 内容相同但文件名不同的严格重复项；
- 1 个内容损坏文件。
- 1 个尺寸超过候选目标限制的 PNG；
- 1 个文件大小超过候选目标限制的 GIF。

每个有效图像包含由程序绘制的唯一编号和色块，不使用外部素材。生成清单写入 `target/poc/generated/manifest.json`，记录唯一可导入数 `30`、严格重复组数 `1`、损坏数 `1`、超限数 `2`。`preflight-fixtures` 必须证明重复、损坏和超限内容在触发微信自动化前被正确分类。

- [ ] **Step 6: 运行单元、CLI 与恢复测试**

```bash
cargo test -p sticker-job --test recovery
cargo test -p sticker-poc --test cli
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

Expected：全部退出 `0`；CLI 测试断言未知版本、缺少权限、输出路径越界都返回非零状态和固定错误码。

- [ ] **Step 7: 提交批任务和 CLI**

```bash
git add Cargo.toml Cargo.lock crates/sticker-job crates/sticker-poc
git commit -m "feat: 添加可恢复 PoC 批任务"
```

---

### Task 8: 执行真实环境硬门槛验证并生成 GO/NO-GO 报告

**Files:**
- Create: `fixtures/media/README.md`
- Create: `docs/research/poc-report-schema.md`
- Create after execution: `docs/research/2026-08-12-macos-qq-wechat-poc-result.md`

**Interfaces:**
- Consumes: 前七个任务的二进制与本地证据。
- Produces: 不包含个人数据的提交版结论报告，以及明确的 `GO` 或 `NO-GO`。

- [ ] **Step 1: 写明测试素材和报告脱敏规则**

`fixtures/media/README.md` 必须说明媒体由 `generate-fixtures` 生成且不提交二进制。

`poc-report-schema.md` 允许提交的字段只有：

```text
测试日期
macOS/CPU 架构
QQ bundle ID 与版本
微信 bundle ID 与版本
权限是否成功授权
QQ 可见收藏数量与扫描有效数量
测试集总数、唯一可导入数、重复数、损坏数、超限数
导入尝试数、Verified、Unverified、Failed、Skipped 数量
中断恢复是否出现重复
前台切换是否安全暂停
网络审计是否发现本进程连接
三个硬门槛分别 PASS/FAIL
最终 GO/NO-GO
失败错误码与不含路径的摘要
```

禁止字段包括账号、昵称、原始/相对路径、文件名、完整哈希、图片、缩略图、AX 原始树和聊天内容。

- [ ] **Step 2: 准备 QQ 测试账号并验证源解析硬门槛**

先生成并预检本地测试集：

```bash
mkdir -p target/poc
cargo run -p sticker-poc -- generate-fixtures --output target/poc/generated --valid-count 30
cargo run -p sticker-poc -- preflight-fixtures --input target/poc/generated
```

Expected：`target/poc/generated/importable/` 只包含 30 个唯一、有效且未超限的表情；重复、损坏和两个超限文件只存在于对应隔离目录。通过 QQ 官方界面把 `importable/` 中的 30 项导入一个个人收藏初始为空的 QQ 测试账号。该外部写操作必须由用户在场确认和触发。

退出 QQ 后运行只读扫描，避免数据库或媒体写入竞争：

```bash
STICKER_QQ_ROOT="$HOME/Library/Containers/com.tencent.qq/Data"
cargo run -p sticker-poc -- qq-scan --root "$STICKER_QQ_ROOT" --output target/poc/qq-snapshot.json
```

随后在 QQ 测试账号界面记录可见个人收藏数量，抽查程序生成的测试表情缩略图。PASS 条件：

- 发现唯一 `personal_emoji/Ori`；
- 有效扫描数量与界面可见数量均为 30；
- PNG、透明 PNG、GIF 动图、WebP 动图和静态 WebP 均可解码并得到稳定指纹；
- 抽查 10 个项目内容一致；
- 扫描前后源文件的大小和修改时间不变。

任一条件失败，记录 `NO-GO: SourceParseFailed` 并停止正式 MVP 计划。

- [ ] **Step 3: 验证微信 Accessibility 硬门槛**

登录微信测试账号，人工进入个人表情管理页，然后运行：

```bash
cargo run -p sticker-poc -- profile-check --profile profiles/wechat/4.1.10-zh-Hans.json
```

依次让工具检查准备页、文件选择器和确认页。PASS 条件：每个关键状态都能通过 role + semantic label 唯一定位，切换到其他前台应用后下一动作返回 `TargetUiMismatch`，没有任何无关点击。

如果只能依靠屏幕坐标或截图猜测控件，记录 `NO-GO: TargetUiMismatch`，不降低安全标准。

- [ ] **Step 4: 运行 30 项批导入和目标唯一验证**

```bash
STICKER_QQ_ROOT="$HOME/Library/Containers/com.tencent.qq/Data"
STICKER_WECHAT_ROOT="$HOME/Library/Containers/com.tencent.xinWeChat/Data"
cargo run -p sticker-poc -- wechat-snapshot --root "$STICKER_WECHAT_ROOT" --output target/poc/wechat-before.json
cargo run -p sticker-poc -- run-batch --qq-root "$STICKER_QQ_ROOT" --source-snapshot target/poc/qq-snapshot.json --wechat-root "$STICKER_WECHAT_ROOT" --profile profiles/wechat/4.1.10-zh-Hans.json --db target/poc/job.sqlite3
```

PASS 条件：

- 30 个项目全部来自 QQ 扫描快照，而不是生成目录；
- 30 个唯一有效项目完成导入尝试；
- 本地预检中的严格重复、损坏和超限项均未触发微信自动化；
- 每个 `Verified` 都在微信 after 快照中只有一个新增候选；
- 微信表情栏人工抽查 10 项与生成素材一致；
- 没有项目在未验证时显示成功。

- [ ] **Step 5: 注入中断并验证恢复幂等**

优先切换到第二个个人收藏为空的微信测试账号；如果只能复用原测试账号，必须先取得用户明确确认，再由用户手动删除本轮加入的 30 个带编号测试表情，不得让工具自动删除。随后使用新的数据库运行：

```bash
cargo run -p sticker-poc -- run-batch --qq-root "$STICKER_QQ_ROOT" --source-snapshot target/poc/qq-snapshot.json --wechat-root "$STICKER_WECHAT_ROOT" --profile profiles/wechat/4.1.10-zh-Hans.json --db target/poc/recovery.sqlite3 --stop-after 12
cargo run -p sticker-poc -- resume --qq-root "$STICKER_QQ_ROOT" --wechat-root "$STICKER_WECHAT_ROOT" --profile profiles/wechat/4.1.10-zh-Hans.json --db target/poc/recovery.sqlite3
```

Expected：第 12 项恢复时先扫描微信；目标已存在则直接 `Verified`，不存在才请求用户确认重试。最终微信中无重复的程序生成编号。

- [ ] **Step 6: 验证运行时无网络连接**

运行批任务期间在另一个终端执行：

```bash
lsof -n -P -i -a -c sticker-poc
lsof -n -P -i -a -c macos-ax-helper
```

Expected：两个命令均无输出。注意 QQ/微信自身的网络连接不属于本工具进程，报告中不得把它们混为本工具连接。

- [ ] **Step 7: 生成并人工审阅脱敏报告**

```bash
cargo run -p sticker-poc -- report --db target/poc/job.sqlite3 --sanitized --output docs/research/2026-08-12-macos-qq-wechat-poc-result.md
rg -n '/Users/|Library/Containers|[0-9a-f]{32,}|qq-snapshot|wechat-before|\.png|\.gif|\.webp' docs/research/2026-08-12-macos-qq-wechat-poc-result.md
```

Expected：`rg` 无输出。人工确认报告只包含 schema 允许字段。

最终结论规则：

- 三个硬门槛全部 PASS，且中断恢复无重复、无误点击、无网络连接：`GO`；
- 任一硬门槛 FAIL：`NO-GO`，停止 Tauri UI 与 MVP 开发，转为“本地整理与兼容导出”方向重新 brainstorming。

- [ ] **Step 8: 最终全量验证并提交报告**

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
swift test --package-path native/macos-ax-helper
git diff --check
git status --short
```

Expected：所有测试与静态检查通过；Git 只出现三份预期文档，不包含 `target/poc/` 或媒体。

```bash
git add fixtures/media/README.md docs/research/poc-report-schema.md docs/research/2026-08-12-macos-qq-wechat-poc-result.md
git commit -m "docs: 记录表情迁移 PoC 结论"
```

---

## Execution checkpoints

1. Task 1–4 完成后检查纯 Rust 内核、QQ 扫描和验证算法，不申请 Accessibility。
2. Task 5–6 完成后由用户授权并审阅 AX 树脱敏结果；profile-check 失败则立即 `NO-GO`。
3. Task 7 完成后只用程序生成夹具验证恢复逻辑。
4. Task 8 的真实客户端操作必须由用户在场触发；任何自动化异常立即停止。

## Completion definition

本计划完成不等于产品完成。只有以下证据齐全才算 PoC 完成：

- Git 中存在所有单元/契约测试与脱敏报告；
- `cargo test --workspace`、Clippy、Swift tests 全部通过；
- 真实 QQ 源解析数量与界面一致；
- 30 个唯一有效测试表情从 QQ 扫描结果进入微信导入流程；
- 每个成功项均有目标目录唯一匹配证据；
- 中断恢复不重复导入；
- 前台切换和控件异常不会误操作；
- 本工具进程无网络连接；
- 报告给出可复核的 `GO` 或 `NO-GO`，不使用模糊结论。
