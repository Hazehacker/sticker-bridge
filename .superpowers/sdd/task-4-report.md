# Task 4 Report: 微信目录前后快照唯一差异验证

## 实现

- 新增 `verify_added_asset`：仅以 `relative_path` 不存在于前快照的资产作为候选。
- 新增 `VerifyOutcome`：唯一候选为 `Verified`，无候选为 `Missing`，多个候选为 `Ambiguous`。
- 候选匹配使用严格 SHA-256 相等或 `MediaFingerprint::matches_transcoded`；严格 SHA 和转码候选同时存在时仍按两个候选处理，返回 `Ambiguous`。

## TDD 证据

先新增 `crates/sticker-scan/tests/delta_verify.rs`，随后运行：

```text
cargo test -p sticker-scan --test delta_verify
error[E0432]: unresolved imports `sticker_scan::VerifyOutcome`, `sticker_scan::verify_added_asset`
no `verify_added_asset` in the root
```

该失败符合预期；实现后同一测试集通过 7/7。

## 覆盖边界

- 唯一严格 SHA 匹配验证成功。
- 唯一合法转码候选验证成功。
- 两个转码候选返回 `Ambiguous`。
- 一个严格 SHA 与一个转码候选同时存在返回 `Ambiguous`。
- 前快照已有路径，以及该路径在后快照内容发生变化，均不计为新增。
- 畸形 visual fingerprint 不得作为转码匹配候选。

## 验证

已在实现后执行并通过：

```text
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
git diff --check
```

`cargo test --workspace`：30 passed，0 failed（sticker-core 15、sticker-scan 15，含 7 个差异验证测试）。
