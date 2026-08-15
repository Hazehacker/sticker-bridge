# PoC 媒体夹具

本目录只保存夹具契约说明，不保存或提交任何图片、动画、清单等二进制产物。所有测试媒体均由 `sticker-poc` 在本机以确定性程序生成，不依赖外部素材，也不应包含真实账号数据。

## 本地生成

在仓库根目录运行：

```bash
cargo run -p sticker-poc -- generate-fixtures --output target/poc/generated --valid-count 30
```

生成目录位于已忽略的 `target/poc/` 下。不要把 `target/`、生成的媒体文件或 `manifest.json` 加入 Git。

固定契约共 34 项：

- `importable/`：30 个内容唯一、可解码的有效项，包括 10 个不透明 PNG、6 个透明 PNG、6 个两帧 GIF、4 个两帧动画 WebP 和 4 个静态 WebP；
- `duplicate/`：1 个与首个有效 PNG 字节完全相同的严格重复项；
- `corrupt/`：1 个无法解码的损坏项；
- `candidate-oversize/`：2 个候选超限项，分别用于覆盖候选尺寸阈值和候选字节数阈值。

30 个唯一有效项均带有程序绘制的两位编号和色块，便于在客户端缩略图中人工抽查。重复、损坏和 candidate oversize 项必须与 `importable/` 隔离，不能进入后续导入列表。

## 本地预检

生成后、执行任何客户端自动化前运行：

```bash
cargo run -p sticker-poc -- preflight-fixtures --input target/poc/generated
```

只有预检成功并确认固定 34 项分类、30 项内容唯一、异常项均处于隔离目录后，才可进入 Task 8 的人工兼容性测试。

`candidate-oversize` 使用的是 PoC 夹具候选阈值，只用于验证预检分类逻辑，不代表 QQ 或微信的真实尺寸、字节数限制。真实限制必须在 Task 8 中针对明确的客户端 bundle ID、版本和平台组合实测；未完成实测时一律记录为 `NOT_RUN` 或 `UNKNOWN`，不得猜测。
