# macOS QQ → 微信 PoC 脱敏报告 Schema

本文定义可提交 PoC 结论报告的字段白名单。报告只能记录聚合结果、兼容性身份和固定错误码，不得记录可还原账号、媒体或本机目录的信息。

## 状态值

- `PASS`：已执行，且有证据满足对应条件。
- `FAIL`：已执行，且有证据不满足对应条件。
- `NOT_RUN`：尚未执行，或因前置门槛失败而按计划跳过。
- `UNKNOWN`：已尝试采集，但现有证据不足以判断。

未知或未测试的值必须明确写成 `UNKNOWN` 或 `NOT_RUN`。不得用默认值、推测值、候选阈值或“预计通过”代替证据。

## 允许字段

除本节字段外，不得向提交版报告增加其他字段。

| 字段 | 允许值或格式 | 说明 |
| --- | --- | --- |
| `test_date` | `YYYY-MM-DD` | 测试日期，不记录精确时间、时区或地点。 |
| `platform.macos` | 版本号或 `NOT_RUN`/`UNKNOWN` | macOS 版本。 |
| `platform.cpu_arch` | 架构名或 `NOT_RUN`/`UNKNOWN` | 例如 `arm64`；不记录设备型号或序列号。 |
| `qq.bundle_id` | bundle ID 或 `NOT_RUN`/`UNKNOWN` | QQ 应用身份。 |
| `qq.version` | 客户端版本或 `NOT_RUN`/`UNKNOWN` | 与本次证据对应的版本。 |
| `wechat.bundle_id` | bundle ID 或 `NOT_RUN`/`UNKNOWN` | 微信应用身份。 |
| `wechat.version` | 客户端版本或 `NOT_RUN`/`UNKNOWN` | 与本次证据对应的版本。 |
| `accessibility_permission` | `PASS`/`FAIL`/`NOT_RUN`/`UNKNOWN` | Accessibility 权限是否成功授权；不包含授权界面截图。 |
| `qq.visible_favorites_count` | 非负整数或 `NOT_RUN`/`UNKNOWN` | QQ 界面人工可见的个人收藏数量。 |
| `qq.scanned_valid_count` | 非负整数或 `NOT_RUN`/`UNKNOWN` | 只读扫描得到的有效数量。 |
| `fixtures.total_count` | 非负整数或 `NOT_RUN`/`UNKNOWN` | 测试集总数；固定夹具的预期值为 34。 |
| `fixtures.unique_importable_count` | 非负整数或 `NOT_RUN`/`UNKNOWN` | 唯一可导入数量；固定夹具的预期值为 30。 |
| `fixtures.duplicate_count` | 非负整数或 `NOT_RUN`/`UNKNOWN` | 严格重复项数量。 |
| `fixtures.corrupt_count` | 非负整数或 `NOT_RUN`/`UNKNOWN` | 损坏项数量。 |
| `fixtures.candidate_oversize_count` | 非负整数或 `NOT_RUN`/`UNKNOWN` | 按 PoC 候选阈值分类的超限项数量，不表示客户端真实限制。 |
| `import.attempted_count` | 非负整数或 `NOT_RUN`/`UNKNOWN` | 实际触发目标导入动作的项目数。 |
| `import.verified_count` | 非负整数或 `NOT_RUN`/`UNKNOWN` | 状态为 `Verified` 的项目数。 |
| `import.unverified_count` | 非负整数或 `NOT_RUN`/`UNKNOWN` | 状态为 `Unverified` 的项目数。 |
| `import.failed_count` | 非负整数或 `NOT_RUN`/`UNKNOWN` | 状态为 `Failed` 的项目数。 |
| `import.skipped_count` | 非负整数或 `NOT_RUN`/`UNKNOWN` | 状态为 `Skipped` 的项目数。 |
| `recovery.no_duplicate` | `PASS`/`FAIL`/`NOT_RUN`/`UNKNOWN` | `PASS` 表示中断恢复后未观察到重复导入；`FAIL` 表示观察到重复。 |
| `frontmost.safe_pause` | `PASS`/`FAIL`/`NOT_RUN`/`UNKNOWN` | `PASS` 表示切换前台应用后工具安全暂停且无误操作。 |
| `network.process_connection_audit` | `PASS`/`FAIL`/`NOT_RUN`/`UNKNOWN` | `PASS` 表示审计未发现本工具进程网络连接；QQ/微信自身连接不计入。 |
| `gates.source_parse` | `PASS`/`FAIL`/`NOT_RUN`/`UNKNOWN` | 硬门槛一：QQ 源解析。 |
| `gates.target_import` | `PASS`/`FAIL`/`NOT_RUN`/`UNKNOWN` | 硬门槛二：微信可见导入。 |
| `gates.target_verify` | `PASS`/`FAIL`/`NOT_RUN`/`UNKNOWN` | 硬门槛三：微信目标唯一验证。 |
| `decision` | `GO`/`NO-GO`/`NOT_RUN`/`UNKNOWN` | 最终结论。只有三个硬门槛全为 `PASS`，且恢复、前台切换和网络审计均为 `PASS` 时才能写 `GO`；任一硬门槛为 `FAIL` 时必须写 `NO-GO`。 |
| `errors[].code` | 下列固定错误码之一 | 只记录实际出现的错误；没有错误时使用空列表。 |
| `errors[].summary` | 不含敏感信息的短摘要 | 只说明失败类别，不得复制底层异常、路径、文件名、哈希或客户端内容。 |

## 固定错误码摘要

提交版报告只允许记录当前 PoC CLI 已定义的固定错误码：

- 参数、路径与输出：`E_INVALID_ARGS`、`E_INPUT_PATH`、`E_OUTPUT_PATH`、`E_OUTPUT_WRITE`、`E_OUTPUT_NOT_EMPTY`、`E_FIXTURE_WRITE`；
- 夹具、预检、扫描与源数据：`E_PREFLIGHT`、`E_QQ_SCAN`、`E_WECHAT_SCAN`、`E_SOURCE_SNAPSHOT`、`E_SOURCE_CHANGED`、`E_SOURCE_UNSUPPORTED`、`E_STAGING`；
- profile 与 Accessibility：`E_PROFILE_UNSUPPORTED`、`E_AX_PERMISSION`、`E_AX_PROTOCOL`、`E_TARGET_CLOSED`、`E_TARGET_TIMEOUT`、`E_TARGET_UI_MISMATCH`；
- 批任务与持久化：`E_JOB_ASSETS`、`E_JOB_DB`、`E_JOB_DB_EXISTS`、`E_JOB_DB_NOT_FOUND`、`E_JOB_LOCK`、`E_JOB_LOCKED`、`E_BATCH`、`E_BATCH_PAUSED`、`E_BATCH_INCOMPLETE`、`E_BATCH_FAILURES`；
- 报告发布：`E_REPORT_OUTPUT`、`E_REPORT_OUTPUT_EXISTS`。

`E_HELP` 仅用于正常帮助输出，进程以状态码 `0` 退出，不得写入 `errors`。

错误摘要示例可写“Accessibility 权限未授权”或“目标界面不匹配”。不得写命令参数、底层错误原文或任何可定位本机数据的值。

## 禁止字段与内容

以下内容即使经过截断、编码或别名处理也不得进入提交版报告：

- 账号标识、QQ 号、微信号、昵称、头像或其他个人信息；
- 绝对路径、相对路径、目录名、文件名或命令行中的真实路径参数；
- 完整内容哈希、部分内容哈希、媒体指纹或可用于关联同一媒体的稳定标识；
- 原始图片、动画、缩略图、Base64 媒体或其可逆编码；
- Accessibility 原始树、控件树 dump、截图或未脱敏的控件文本；
- 聊天内容、联系人、群组、会话标题或消息元数据；
- 原始 CLI stdout/stderr、SQLite 内容、扫描 JSON、snapshot JSON 或 helper JSONL。

## 脱敏审计

生成提交版结果后，至少执行一次自动扫描：

```bash
REPORT_FILE=docs/research/2026-08-12-macos-qq-wechat-poc-result.md
rg -n '/Users/|Library/Containers|[0-9a-fA-F]{32,}|qq-snapshot|wechat-before|\.png|\.gif|\.webp' "$REPORT_FILE"
```

预期 `rg` 无输出。该命令只能发现常见泄漏模式，不能替代人工逐字段审阅；提交前还必须确认报告只使用“允许字段”白名单，并且所有未执行或证据不足的项目均明确为 `NOT_RUN` 或 `UNKNOWN`。
