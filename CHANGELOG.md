<a name="2.5.17"></a>
## 2.5.17 (2026-12-25)

- 新增快捷片段 iCloud 云盘多机副本同步：保持本地 `owl_templates.json`（`formatVersion: 1`）完全向后兼容，以 `0600` 侧边文件 `owl_template_sync_state.json` 记录条目级 LWW 元数据、删除墓碑与设备 ID，在 `~/Library/Mobile Documents/com~apple~CloudDocs/Apps/Owltype/templates/replicas/` 按设备单写副本合并；支持首次同步跨 UUID 精确内容去重、复用 `AutomaticConflictTracker` 的确定性触发词冲突降级、`.icloud` / File Provider 未下载占位识别与 90 天安全墓碑回收、`exposedToAgents` 严格本机隔离、后台串口队列防抖监听与空闲边界热刷新，以及「快捷片段」设置页原生 iCloud 同步开关与状态提示。（#496）
- Add opt-in iCloud Drive replica sync for Quick Snippets: keep `owl_templates.json` (`formatVersion: 1`) untouched with a private `0600` sidecar `owl_template_sync_state.json` and single-writer per-device replicas under `~/Library/Mobile Documents/com~apple~CloudDocs/Apps/Owltype/templates/replicas/`; implement deterministic Rust LWW + tombstone merging, cross-UUID exact-content deduplication on first sync, conflict projection reusing `AutomaticConflictTracker`, `.icloud` / File Provider `.notDownloaded` placeholder awareness with safe 90-day tombstone GC, machine-local `exposedToAgents` isolation, background serial queue watching with idle-boundary live reload, and a native iCloud sync control strip in Quick Snippets Settings. (#496)

<a name="2.5.16"></a>
## 2.5.16 (2026-12-21)

- 统一宿主文本投递策略与焦点调度：在 `owl-app-core::host_delivery` 收口插入与选区替换的宿主能力评估与焦点恢复状态机，要求重绑 IMK 客户端前核验实时同输入框状态，并在选区改写粘贴前校验目标焦点与进程 PID（目标失效时退回仅复制）。（#483）
- 修复 AI 网关与写作能力底层：修复 Responses API 丢弃 `responseFormat` 结构化输出配置的问题，引入统一防重定向 `OwlLLMTransport` 保护豆包与 DeepSeek 联网检索、流式请求与来源核验；收拢 `OwlLLMGateway` / `OwlSourceVerification` / `OwlWebSearch`，合并重复写作技能为 `OwlStructuredDrafting` 与 `OwlSelectionPolish`，移除失效 `legacyKeyProvider` 及冗余影子 E2E 测试。（#482, #487）
- 抽取零新增依赖共享契约 `owl-agent-contract` 并优化 Agent 执行面：去重 MCP 与核心协议定义并统一 `ErrorData` 驼峰字段；将模板查询/执行批处理化（支持超大模板隔离分块）、调用日志升级为 O(1) 追加、静态缓存结果标题，并收口 `delivery.rs` 规范 `outcome_code` 测试路径。（#481, #484）
- 深化打字核心、设置状态与测试基础设施：自动展开合并为单一 Rust `AutomaticExpansion` 引擎并移除 FFI 第 4 参数 `index`（#485）；统一 `@Observable` 领域设置存储，退役 71 字段 `OwlSettingsState` 镜像并引入 `OwlSettingsHost` 收拢闭包传递（#486）；原生键事件直通 Rust 路由并支持会话配置原子生效（#488）；模板编辑、Raycast 导入与选择器投影迁入 Rust `AppSession::Template`（#489）；拆分 `OwlInputController` 候选增强与宿主标点协作者（#490）；测试窗口路由至 Virtual Stage 并抑制单测激活抢焦点（#491）；全量收口强类型 `OwlAppCore` FFI RPC 与共享传输层（#492）。
- Unify host text-delivery capability policy, focus scheduling, and target-verified rewrite paste in `owl-app-core::host_delivery`, requiring live same-field proof before writing to rebound IMK clients and verifying target focus/PID on selection-rewrite paste with copy-only fallback when invalid. (#483)
- Fix Responses API `responseFormat` handling and Doubao/DeepSeek web-search redirect protection via unified `OwlLLMTransport`, consolidate `OwlLLMGateway` / `OwlSourceVerification` / `OwlWebSearch`, collapse duplicate writing skills into `OwlStructuredDrafting` and `OwlSelectionPolish`, and remove dead `legacyKeyProvider` and shadow E2E test debt. (#482, #487)
- Extract the zero-new-dependency `owl-agent-contract` crate shared across `owl-agent-mcp` and `owl-app-core` (fixing `ErrorData` camelCase serialization), batch Agent template operations with oversize isolation, move call-log appends to O(1) and cache outcome titles statically, and unify canonical `delivery.rs` `outcome_code` testing. (#481, #484)
- Deepen typing, settings, and test internals: unify automatic expansion into one Rust `AutomaticExpansion` engine and drop the 4th FFI `index` parameter (#485); replace the 71-field `OwlSettingsState` mirror with unified `@Observable` domain settings stores (#486); route native keys in Rust with atomic session configuration (#488); move template editor, import, and picker projections into Rust `AppSession::Template` sessions (#489); decouple `OwlInputController` candidate-enrichment and punctuation collaborators (#490); route test windows to Virtual Stage without stealing desktop focus (#491); and type `owl-app-core` RPCs over a shared `OwlAppCore` FFI transport (#492).

<a name="2.5.15"></a>
## 2.5.15 (2026-12-15)

- 彻底移除语音输入子系统与麦克风权限：删除 `sources/Voice/`、AI 设置页语音输入卡片、`Info.plist` 中的 `NSMicrophoneUsageDescription` 以及 `Owltype.entitlements` 中的 `com.apple.security.device.audio-input`，避免打字输入法在后台持有麦克风或导致蓝牙耳机从 A2DP 降级为 16 kHz 单声道 HFP 通话模式；保留 `agent-bridge` v2 契约中 `voiceInputEnabled: false` 兼容字段，并在打包清单校验与单元测试中新增防回退门禁。（#479）
- Remove the voice input subsystem and microphone capability completely: delete `sources/Voice/`, the voice input settings card, `NSMicrophoneUsageDescription` in `Info.plist`, and `com.apple.security.device.audio-input` in `Owltype.entitlements` so the typing input method can never hold the microphone or force Bluetooth headphones from A2DP stereo into 16 kHz mono HFP mode; keep `voiceInputEnabled: false` in the `agent-bridge` v2 contract and enforce zero microphone/audio-capture APIs in manifest checks and unit tests. (#479)

<a name="2.5.14"></a>
## 2.5.14 (2026-12-15)

- 本机 Agent 接入升级为同构深度领域契约（`contractVersion = 2`，保持 `protocolVersion = 1` 与既有 5 个工具完全兼容）：在 `owltype-mcp` 新增自动派生的 `owltype_snapshot`、`owltype_query` 与 `owltype_act`（总计 8 个 MCP 工具），支持脱敏快照、键盘/置顶词/调用日志/TIS 与宿主能力查询，以及受独立默认关闭开关 `OwlAgentAllowConfigWrite` 保护的可逆配置写入，并在调用记录中附带经 `sysctl`/`proc_pidpath` 核验的父进程来源。（#473）
- 统一设置页与悬浮面板的无障碍可观测性：新增集中式 `OwlAccessibilityID` 注册表与语义 `accessibilityValue`，升级共享控件及全部 11 个设置页、候选窗、状态条、语音胶囊、AI 面板与投递面板支持 `AXPress` 与免 OCR 读取，并落地静态加实时 AX 防回归测试 `OwlAccessibilityRegistryTests`。（#474）
- 随包单二进制 `Contents/Helpers/owltype-mcp` 内嵌多模式 `--json` CLI（软链为 `owltype` 时自动切入 CLI 模式，无参 `owltype-mcp` 保持 stdio MCP 兼容），提供确定性退出码与错误信封；「设置 → Agent 接入」新增二级写权限开关、实时桥接状态与 `~/.local/bin/owltype` 一键安装卡片，并在 `scripts/ime-acceptance-host.swift` 补齐只读脱敏 `ax-snapshot`。（#475）
- Upgrade local Agent access to an isomorphic deep-domain contract (`contractVersion = 2`, keeping `protocolVersion = 1` and all 5 existing tools wire-compatible): add `owltype_snapshot`, `owltype_query`, and `owltype_act` derived from `bridge.schema.json` (8 MCP tools total), gated behind a default-off `OwlAgentAllowConfigWrite` switch for reversible config writes only, with `sysctl`/`proc_pidpath` parent-process provenance in call logs. (#473)
- Centralize macOS Accessibility across Settings and floating panels with a typed `OwlAccessibilityID` registry, semantic `accessibilityValue` readouts, `AXPress` support on interactive cards and candidate rows, and static plus live `OwlAccessibilityRegistryTests` regression checks. (#474)
- Embed a multicall `--json` CLI with deterministic exit codes into the existing signed `Contents/Helpers/owltype-mcp` binary (invokable via `owltype` symlink while keeping zero-arg `owltype-mcp` stdio MCP unchanged), add the config-write toggle, bridge status readout, and user-space `~/.local/bin/owltype` installer card in Agent settings, and add read-only redacted `ax-snapshot` to `scripts/ime-acceptance-host.swift`. (#475)

<a name="2.5.13"></a>
## 2.5.13 (2026-12-12)

- 中文半角输入时，`$` 直接上屏，可连续写 `$2`、`$demo-task` 或 `$HOME/bin`。按逗号或空格接着写中文，`${HOME}` 和 `$(pwd)` 闭合后也能直接接中文。拼音输入 `rmb` 仍可选人民币符号。（#470）
- In Chinese half-width mode, type `$2`, `$demo-task` or `$HOME/bin` directly. Resume Chinese after a comma, a space or the closing delimiter in `${HOME}` and `$(pwd)`. Pinyin users can still type `rmb` to select a yuan symbol. (#470)

<a name="2.5.12"></a>
## 2.5.12 (2026-12-10)

- 全面优化打字热路径延迟：冷建词库代次改用 macOS APFS `clonefile` 写时复制（带 101 字节 SQLite 头校验与权限收口）、延迟懒并五笔词库、会话持有可取消 `F_RDADVISE` 预热、并行 n-gram 加载与 SQLite 头指纹缓存，冷开时间由 `2.53 s` 降至 `7.9 ms`（`320×`），热开由 `6.09 ms` 降至 `1.02 ms`（`5.95×`）。（#464）
- 神经重排接入 macOS `Accelerate.framework`（`cblas_sgemm$NEWLAPACK`、`cblas_sgemv$NEWLAPACK`、`vvexpf`、`vDSP`）批量前缀树前向推理，配合常驻 `SettledWorker` 线程与 release thin LTO，4.3M 键盘重排模型热态 P95 由 `9.30 ms` 降至 `1.41 ms`（`6.59×`），24M 停顿重排模型 P95 由 `69.68 ms` 降至 `4.59 ms`（`15.2×`），全部落入 120Hz `8.33 ms` 帧预算内且与标量参考排序 100% 一致。（#464）
- 精简 Swift 宿主单键路径：跳过常规字母的非标点 IMK `selectedRange`/`attributedSubstring` IPC（`26 → 0`），增加模板 `"🦉["` 前缀快路径、不可变自动展开前缀缓存、重入安全的本地字体目录缓存、`Equatable` 重排配置对比及合并版候选窗异步重排；并新增分层本地门禁缓存与性能验收板脚本。（#462, #463, #464）
- 重设计「快捷片段」新手工作台：在 `owl-app-core` 新增 UTF-16 光标插入、`[占位符]` 自动检测与一键转换、分类切换及内置 3 条新手入门包规则；SwiftUI 设置页升级为双栏独立滚动 `SettingsCard` 布局、空库新手引导卡、触发前缀一键修复、`{clipboard}`/`{date}` 隐私安全预览与折叠高级设置，并补齐 `--reload` 自动展开热刷新。（#466）
- Eliminate typing hot-path stalls: stage dictionary generations via macOS APFS `clonefile` (with 101-byte SQLite header validation and permission clamping), deferred lazy Wubi merging, session-owned cancellable `F_RDADVISE` prefetch, parallel n-gram loading, and SQLite header-fingerprinted caches, cutting cold generation open from `2.53 s` to `7.9 ms` (`320x`) and warm reopen from `6.09 ms` to `1.02 ms` (`5.95x`) (#464).
- Accelerate local neural reranking on Apple Silicon via macOS `Accelerate.framework` (`cblas_sgemm$NEWLAPACK`, `cblas_sgemv$NEWLAPACK`, `vvexpf`, `vDSP`) batched prefix-trie scoring, a persistent `SettledWorker` thread, and workspace thin LTO, lowering 4.3M keyboard warm P95 from `9.30 ms` to `1.41 ms` (`6.59x`) and 24M settled P95 from `69.68 ms` to `4.59 ms` (`15.2x`) inside the 120Hz `8.33 ms` frame budget with 100% ranking parity (#464).
- Trim per-keystroke Swift host overhead by skipping non-punctuation IMK `selectedRange`/`attributedSubstring` IPCs (`26 -> 0` on `a..z`), adding `"🦉["` template prefix fast paths, immutable expansion prefix and reentrancy-safe font catalog caches, `Equatable` rerank config comparison, and coalesced candidate-panel reframing, alongside tiered local merge gate caching and performance acceptance tooling (#462, #463, #464).
- Redesign Quick Snippets Studio for beginners: add UTF-16 cursor-aware insertion, `[placeholder]` bracket detection and one-click conversion, category editing, and a validated 3-item starter pack in `owl-app-core`; upgrade `OwlTemplatePage` to a 2-column `SettingsCard` layout with empty-library starter card, one-click `;` trigger prefix repair, privacy-safe `{clipboard}`/`{date}` preview, collapsed advanced settings, and `--reload` automatic-expansion refresh (#466).

<a name="2.5.11"></a>
## 2.5.11 (2026-12-07)

- 重构 AI 写作面板激活方式：废除会劫持大写 `K` 的 `Shift+K` 与吞键卡顿的裸 `/ai` 拦截器，并入统一热键槽位 `OwlHotKeySlot.aiWritingPanel`（默认 `⌃⇧K`，默认开启且关闭即释放按键，支持 AI 与键盘设置页自定义录制，接入 `OwlHotKeyEventTap` 与延迟 IMK 双通道并抑制自动重复）。（#460）
- 统一空闲输入框、组字与选区召唤上下文解析，修复 Chromium / Electron / Tabbit 宿主下 `.typing` 回写与宿主激活等待并加固密码框 AX 前置拦截、同字段原生客户端重绑定、只读选区 honest 复制提示与超时/退出剪贴板保全。（#460）
- Redesign AI Writing Panel activation: replace uppercase-`K`-hijacking `Shift+K` and the raw `/ai` keystroke swallower with unified customizable `OwlHotKeySlot.aiWritingPanel` (default `⌃⇧K`, enabled by default and cleanly released when disabled, wired through EventTap and deferred IMK fallback with auto-repeat suppression) (#460).
- Unify idle-field, composing, and selection context resolution and harden native + Chromium/Electron/Tabbit writeback with host reactivation, explicit secure-field AX classification ahead of role whitelisting, verified same-field IMK client rebinding, honest read-only selection copy fallback, and lossless clipboard preservation on timeout or host exit (#460).

<a name="2.5.10"></a>
## 2.5.10 (2026-12-06)

- 快捷片段按 System 1 直觉重构：自动展开前缀由仅限 `;;` 放开为通用符号前缀（`;`、`;;`、`/`、`\`、`:`）并默认开启自动展开，新建与导入（含 Raycast）默认即时展开，速发面板未配置时默认快捷键设为 `⌃⇧S`。（#458）
- 自动展开改用 Preedit-First IMK 行内原子替换，消除热路径 Chromium AX 轮询；Electron、Chrome、Cursor、Antigravity 与 Tabbit 浏览器（`com.tab-browser.tabbit` 归类为 `chromium`）在面板或带参填表投递时走无损多类型剪贴板暂存粘贴回退并保护原剪贴板，同时隔离 Agent Bridge 严格只读回验契约，保留单按 Shift 切英文与 `/ai` 共存。（#458）
- 新增 `scripts/install-release.sh` 公证安装与活跃进程校验流程，并将面板与默认配置规则收口为 SwiftLint 与单测可执行门禁。（#456, #457）
- Redesign snippets for System 1 ergonomics: generalize automatic expansion from `;;`-only to symbol prefixes (`;`, `;;`, `/`, `\`, `:`), enable automatic expansion by default for new and Raycast-imported symbol snippets, and default the unconfigured quick-send panel hotkey to `⌃⇧S` (#458).
- Switch automatic expansion to Preedit-First inline IMK replacement without Chromium AX polling, add lossless multi-type clipboard paste fallback with transient markers and rollback for Electron/Chromium/Tabbit (`com.tab-browser.tabbit`) hosts while keeping Agent Bridge strict verified delivery isolated, and preserve Shift-tap ASCII toggle alongside `/ai` coexistence (#458).
- Add notarized release installer verification (`scripts/install-release.sh`) and enforce panel/defaults invariants via SwiftLint and unit tests (#456, #457).

<a name="2.5.9"></a>
## 2.5.9 (2026-12-04)

- 「成对输入」改为默认关闭，保留设置开关及关闭时正常的引号前后交替；已设置的偏好不变。
- 同步键盘设置说明与水杉默认值对照文档。
- Default paired punctuation to off, retaining the settings toggle and normal quote alternation when disabled; existing preferences remain unchanged.
- Update the keyboard settings description and MSIME defaults comparison.

<a name="2.5.8"></a>
## 2.5.8 (2026-12-04)

- 上游水杉 `msime` 引擎升级至 `macos-v0.61.0`、官方 SQLite 词库与神经重排模型升级至 `dict-v2.1.19`（`packageVersion` 由 `5` 升至 `6`，`rusqlite` 升至 `0.43`），逐条重放全部 11 项适配补丁并通过 17 套拼音与五笔双端 2,397 步 0 差异回归与神经模型对照。（#444）
- 重构 `owl-app-core` 为单向无环域模块并归拢 `owl-msime-ffi` 单元测试目录、补充裸指针 C FFI `unsafe` 与 `# Safety` 契约，缓存 18 处热路径正则表达式至 `LazyLock<Regex>`，修复中文语境下密钥脱敏绕过与 Responses token 计算上溢缺陷，并在本地门禁强制接入 `deslop-please` 架构门禁与严格 `cargo clippy` 检查。（#445, #449）
- 为过期停顿神经重排后台任务落地每任务协作取消（`Arc<AtomicBool>`，记录为第 12 条上游适配），在新输入使任务失效后立即归还模型并削减 94.5% 失效后后台 CPU 消耗，同时保持候选排序与提交零差异。（#450）
- 修复语音录音跨代回调串扰、后台线程通知观察者与无锁热路径静态缓存数据竞争（`OwlAppCore` 与 `OwlKeyboardPreferences`，经 Thread Sanitizer 实证修复），以及 Agent 断连取消后继续触碰输入或投递状态的线程所有权缺陷。（#451）
- 统一 `cleanup-app-registrations` 清理入口、修复跨卷发布产物链自测硬链接问题，去重本地门禁并将 `release_checks` 改为四路并行且以 `POSIX_SPAWN_SETSID` 消除 macOS Bash `setpgid` 竞态。（#443, #446, #448, #453）
- Repin upstream `msime` engine to `macos-v0.61.0` and official SQLite dictionaries and neural rerank models to `dict-v2.1.19` (`packageVersion` 5 to 6, `rusqlite` 0.43), replaying all 11 adaptations with zero-diff parity across 17 Pinyin/Wubi trajectories (2,397 events) and neural model parity checks (#444).
- Refactor `owl-app-core` into acyclic domain modules, organize `owl-msime-ffi` unit tests under `ffi_tests/`, document `unsafe` raw-pointer C FFI boundaries, cache 18 hot-path regexes via `LazyLock<Regex>`, fix CJK secret-redaction bypass and Responses token overflow bugs, and enforce both `deslop-please` and strict `cargo clippy --no-deps --all-targets -- -D warnings` in the local gate (#445, #449).
- Add per-job cooperative cancellation (`Arc<AtomicBool>`, Adaptation #12) for stale settled neural rerank workers, immediately returning the model on invalidation to cut post-invalidation worker CPU by 94.5% with zero candidate or commit diffs (#450).
- Fix Swift concurrency thread-ownership bugs with red-then-green and Thread Sanitizer tests: cross-generation voice recorder callbacks, off-main notification observers and unlocked hot-path static caches (`OwlAppCore`, `OwlKeyboardPreferences`), and post-disconnect Agent cancellation races (#451).
- Unify `cleanup-app-registrations`, avoid cross-device hardlinks in release artifact selftests, deduplicate local gate checks, and parallelize `release_checks` via `POSIX_SPAWN_SETSID` to eliminate macOS Bash `setpgid` races (#443, #446, #448, #453).

<a name="2.5.7"></a>
## 2.5.7 (2026-11-28)

- 消除开机未激活时弹出 `soft_cursor` 提示与伪部署通知，合并繁体选项别名为 `traditional` 并仅在用户交互切换时发通知；候选窗隐藏时清空渲染态并停用空闲光标动画，关闭设置窗与引导窗时卸载 SwiftUI 视图以消除后台空闲 CPU 消耗。（#439）
- 删除失效的 `OwlConfig` / `owl_msime_config_*` / `yaml-rust2` 配置栈及历史 Rime 死代码，对齐 `linear`/`vertical` 选项键名并由候选窗设置直接驱动布局标志；移除冗余的 `activeInputController`，统一以 `activatedInputController` 与 `liveControllers` 调度热键、切方案、多会话选项同步与搁浅合成收尾；修复 Sparkle 更新器启动初始化、通知观察者注销与 `.deliverImmediately`、划词/语音空闲全局监听器门控及语音事件双向去重。（#440）
- 删除死代码 `rimeWikiURL`/`openWiki()` 与 9 个未引用本地化键，修正引导页与设置界面的过时 Rime/`Owltype` 文案；模板保存/删除/导入改为按空闲边界延迟触发的轻量宿主短语刷新，不打断正在进行的组字；持久化 `Ctrl+Shift+3` 标点切换与菜单全半角切换并同步到所有存活会话；将全部 18 组自定义单测 `UserDefaults` 隔离至临时目录以杜绝 `~/Library/Preferences/` 空 `.plist` 泄漏。（#441）
- Eliminate startup `soft_cursor` prompts and spurious deployment notifications before activation, consolidate Traditional Chinese option aliases into `traditional` with user-initiated notifications only, clear candidate rendering state and stop idle cursor animation on hide, and tear down SwiftUI views when closing the Settings and Onboarding windows to eliminate idle background CPU usage (#439).
- Delete the dead `OwlConfig` / `owl_msime_config_*` / `yaml-rust2` configuration stack and legacy Rime code, align `linear`/`vertical` option keys while deriving layout flags directly from candidate panel settings, remove redundant `activeInputController` in favor of `activatedInputController` and `liveControllers` for hotkeys, schema switches, multi-session option sync, and stranded-composition cleanup, and fix Sparkle updater initialization, notification observer removal and `.deliverImmediately`, idle global monitor gating for selection/voice, and bidirectional voice event deduplication (#440).
- Delete dead `rimeWikiURL`/`openWiki()` hooks and 9 unreferenced localization keys while updating stale Rime/`Owltype` copy in Onboarding and Settings, replace template save/delete/import redeploys with lightweight host-phrase refreshes deferred to the idle boundary so active compositions are never interrupted, persist `Ctrl+Shift+3` punctuation toggles and menu full-width toggles across all live sessions, and isolate all 18 custom unit-test `UserDefaults` suites into temporary directories to prevent empty `.plist` leaks in `~/Library/Preferences/` (#441).

<a name="2.5.6"></a>
## 2.5.6 (2026-11-15)

- 消除 FFI 胶水层与跨层反向依赖，将 Unicode NFC 排序与大小写包含规则收口至 Rust `foundation_text`，移除 `owl-msime-ffi` 的 `StatelessHost`，拆分 `dispatch_rule` 与 `dispatch_storage`，暴露 `owl_app_abi_version`，并通过注入 `OwlStorageHost` 回调钩子解除 `Engine` 对 `Settings` 的反向依赖。（#435）
- 迁出无状态供应商规则并清理热路径冗余与命名陈旧问题，将工作区与端点规范化收口至 `provider_wire::rule`，移除 `Session::ProviderRegistry` 与 `"uuid"` 主机回调，修复 `OwlProviderProfile.Fields.createdAt` 时间戳解码，简化 `OwlMarkedTextResendPolicy.shouldSend` 为纯 Swift，拆分子模块 `pure_rules`，合并 4 个浅层 Swift 分片并将 `OwlVoiceGrokASRClient` 更名为 `OwlVoiceASRClient`。（#435）
- Eliminate remaining FFI glue and inverted layer dependencies by moving Unicode NFC collation and case-folding rules into Rust `foundation_text`, deleting `StatelessHost` in `owl-msime-ffi`, separating `dispatch_rule` from `dispatch_storage`, exposing `owl_app_abi_version`, and injecting `OwlStorageHost` hooks so `Engine` no longer depends on `Settings` (#435).
- Move stateless provider rules into `provider_wire::rule`, remove `Session::ProviderRegistry` and the `"uuid"` host callback, fix `OwlProviderProfile.Fields.createdAt` timestamp decoding, simplify `OwlMarkedTextResendPolicy.shouldSend` to pure Swift, modularize `pure_rules`, fold 4 shallow Swift shards into their domain owners, and rename `OwlVoiceGrokASRClient` to `OwlVoiceASRClient` (#435).

<a name="2.5.5"></a>
## 2.5.5 (2026-11-14)

- 全库清理 Swift 与 Rust 死代码、无调用方封装及未使用 Cargo 依赖（`unicode-segmentation`、`base64`、`rusqlite`），双模式 Periphery 扫描警告清零且 `sources/` 无 `// periphery:ignore` 豁免，并将 `resetForTesting` 测试钩子迁出生产源码至 `tests/`。（#433）
- 加固运行期生命周期管理（`OwlAgentAccess.start` KVO 防重入保护、`OwlApplicationDelegate` 与 `OwlInputStatusPanel` 通知观察者注销清理、`OwlQuickReplyViewModel` 与 `OwlAIPolishViewModel` `deinit` 取消任务），并补齐行为测试覆盖（`ai_selection`、`host_delivery`、`OwlVoiceAudioRecorder` PCM 截断限制、`provider_wire` 缓存用量解析与 `DeliverParams` 边界）。（#433）
- Sweep unused Swift and Rust code, orphan wrappers, and unused Cargo dependencies (`unicode-segmentation`, `base64`, `rusqlite`) across the repository, reaching zero Periphery warnings in both index-store and standalone scans with zero `// periphery:ignore` suppressions in `sources/` and relocating `resetForTesting` test hooks to `tests/` (#433).
- Harden runtime lifecycle safety (`OwlAgentAccess.start` KVO reentrancy guard, `OwlApplicationDelegate` and `OwlInputStatusPanel` block-observer cleanup, and `OwlQuickReplyViewModel` and `OwlAIPolishViewModel` `deinit` task cancellation) and restore behavioral test coverage across `ai_selection`, `host_delivery`, `OwlVoiceAudioRecorder` PCM clamping, `provider_wire` prompt cache token parsing, and `DeliverParams` bounds (#433).

<a name="2.5.4"></a>
## 2.5.4 (2026-11-14)

- 应用图标恢复为最早版酒红底墨滴，菜单栏同步恢复原版单色墨滴。（#429）
- 加固 Agent 投递的按次调用目标绑定与回调归属校验、MCP Unix 套接字 1 MiB 换行帧上限，以及模板存储单次提交广播。（#431）
- 清理无调用方的 Swift/Rust 封装与无效投递状态，统一模板复制逻辑（`Entry::duplicated`）与供应商重试预算规则。（#432）
- Restore the earliest burgundy-background ink-drop app icon and monochrome ink-drop menu bar icon (#429).
- Enforce Agent delivery per-invocation target binding and callback ownership, a 1 MiB MCP Unix-socket newline frame limit, and single template storage commit notifications (#431).
- Remove zero-caller Swift/Rust wrappers and dead delivery states while centralizing template duplication (`Entry::duplicated`) and provider retry budget rules (#432).

<a name="2.5.3"></a>
## 2.5.3 (2026-11-14)

- 语音识别新增 DeepSeek 供应商，自动复用已配置的 DeepSeek API Key；录音结束后上传识别，无需选择模型。
- DeepSeek ASR 仅发送 WAV 文件，设置页说明自动识别语种、无热词提示及现有 60 秒录音上限。
- Add DeepSeek ASR with shared provider credentials and file-only WAV uploads.

<a name="2.5.2"></a>
## 2.5.2 (2026-11-13)

- 发行包仅支持 Apple Silicon。主程序、Rust 引擎、MCP 助手、Sparkle 更新器和图形安装器统一使用 `arm64`，删除 Intel 构建路径。
- 保留 macOS 14 最低版本与现有词库、模型及输入功能。交付检查拒绝任何包含其他架构的原生组件，两种 PKG 均限制在 Apple Silicon 上安装。
- Ship native Apple Silicon binaries throughout the app, updater, MCP helper, and installer. Retain macOS 14 support and existing input resources and features.

<a name="2.5.1"></a>
## 2.5.1 (2026-11-13)

- 中文名称恢复为法墨输入法，繁体名称为法墨輸入法。保留 Owltype 系统标识、用户数据路径和更新配置。
- Restore the Chinese display name while preserving application identity, user data, and update configuration.

<a name="2.5.0"></a>
## 2.5.0 (2026-11-10)

### 引擎与词库架构升级 | Engine, Dictionary, and Staticlib Consolidation
- 水杉引擎与词库升级至 `macos-v0.59.1` + `dict-v2.1.2`：同步上游水杉 `msime` 引擎至 `macos-v0.59.1`、官方 SQLite 词库至 `dict-v2.1.2`，更新拼音、五笔 86/98、英文、Emoji 与颜文字词库清单、构建溯源及开源许可声明。
- 单一 `libowl_msime_ffi.a` 静态库与随包 SQLite 直连架构：将全部 Rust 业务与引擎接口收敛为单一 `lib/libowl_msime_ffi.a` 通用静态库（并将 `owl-msime-ffi` 拆分为职责清晰的子模块），直接读取随包 `Contents/SharedSupport/msime` SQLite 词库与重排模型，彻底移除历史遗留的 Rime YAML/Lua/dict 种子与打包管线；发布门禁新增对主程序 `Contents/MacOS/Owltype` 可执行文件内 Rust FFI 符号的直接校验。

### 设置交互与浮动面板加固 | Settings Interaction and Non-Activating Panels
- 整行点击热区与后台无感加载：新增 `.owlPlain` 按钮样式与 SwiftLint `owl_plain_button_hit_area` 规则，修复设置侧栏、单选行、模板列表及 Agent 授权开关右侧空白区域点击无响应的问题（同时保留尾部下拉控件的独立无障碍焦点）；模板库、供应商密钥状态（含重复预设 ID 的密钥状态识别）与诊断报告改为后台线程读取（Carbon TIS 查询保留在主线程），切换页面不再阻塞主线程或重置正在编辑的草稿；支持从状态栏菜单直接恢复已最小化的设置窗口。
- 宿主优先的非激活浮动面板策略：候选窗、状态栏、语音胶囊（支持鼠标穿透）与 Agent 投递预览统一继承 `OwlFloatingPanel` 非激活窗口策略，确保弹出或点击面板时绝不抢占宿主输入框的焦点与主窗口状态。

<a name="2.4.3"></a>
## 2.4.3 (2026-11-08)

### 语音输入与供应商收敛 | Voice Input and Provider Alignment
- 水杉单键语音手势与三通道云端语音识别：语音输入改为对齐上游水杉 `msime` 单键手势（按住右 Option 键说话、松手即上屏，录音中按空格锁为免提模式，按 `Option + 其他键` 组合键自动退让），彻底移除复杂的自定义组合键录制器；云端语音识别收敛为 OpenAI（`gpt-transcribe`）、Google Gemini（`gemini-3.5-transcribe` 原生 `:generateContent`）与 OpenAI 账号登录（Codex CLI ChatGPT 听写）三套通道，并在仅配置模型供应商时自动联动已配密钥的 Gemini 或 OpenAI 档案。
- 移除 Grok / xAI 预设与错误文案残留：从 Rust 与 Swift 供应商目录、语音设置及 Keychain 读写中移除 `grok` / `xAI` 预设，并将语音识别异常文案改为按当前激活语音通道动态展示。

<a name="2.4.2"></a>
## 2.4.2 (2026-11-08)

### 安装与维护向导 | Unified Installer and Session Convergence
- 四合一安装与维护向导（`OwltypeInstaller.app`）：重构首装向导为两步引导 + 底部维护抽屉，内置「安装 / 更新输入法」「修复安装（保留词库与配置）」「清空修复（备份用户数据后重建环境）」「彻底卸载（移除应用并可选清理用户数据）」四项能力，并按 TIS 注册与启用状态（`notRegistered` / `registeredButDisabled` / `enabled`）精准分流引导文案与轮询恢复。（#411）
- 非阻塞式安装文件落盘与 IMK 会话收敛：移除 `/Library/Input Methods/Owltype.app` 覆盖安装前的 45 秒 `lsof` 阻塞式自检门禁，避免已落盘文件因后台常驻进程句柄占用而误报「安装失败」；补充 TIS 气泡父源递归注册（参照上游 Fcitx5 / Rime Squirrel）与 macOS 14+ `TISSelectInputSource` 焦点窗口辅助激活（参照微信输入法 WeTypeInstaller），降低覆盖更新后需手动注销重登的概率。（#411）

### 键盘设置与协议校验 | Keyboard Settings and Contract Validation
- 五笔编码提示关闭行为对齐、默认竖排 4 候选与键盘设置横向四标签页：对齐上游水杉 `#10790` 五笔编码提示关闭语义并默认关闭 `OwlKeyboardWubiCodeHint`；默认候选栏改为竖排、每页 4 项；将键盘设置页底部折叠「高级」手风琴替换为顶部横向四标签栏（`方案与状态` / `拼音设置` / `五笔设置` / `标点与习惯`）。（#410）
- Kotone 回复决策契约校验：在保留现有输入行为与旧服务兼容的前提下，对带 `contract` 字段的 Kotone 响应严格校验场景、整数版本、请求/来源及构建字段，并冻结 12 组契约回归样例。（#409）

<a name="2.4.1"></a>
## 2.4.1 (2026-11-03)

### AI 与语音设置 | AI and Voice Settings
- 模型供应商收敛与三卡片设置重组：将「AI」设置页从 6 张零散卡片整合为「模型供应商（配一个就行）」「语音输入 · 云端语音识别」「AI 能力与联网搜索」3 张清晰卡片；预设模型供应商精简为通义千问（Qwen）、豆包（Doubao）、xAI Grok、OpenAI、Google Gemini 与 DeepSeek 六大核心服务商（并保留自定义接入），每行显示能力徽标（如 `LLM · 语音识别`、`LLM · 联网搜索 · 语音润色`）。
- 5 供应商云端语音识别（ASR）预设与密钥自动复用：语音输入新增 xAI Grok、通义千问 Qwen ASR、豆包语音识别、OpenAI Audio 与 Google Gemini Audio 五套云端 ASR 预设，支持一键切换接口与模型；当已在上方模型供应商中配置同厂商密钥时自动复用（显示「已复用供应商密钥」），也支持单独配置或清除语音专属 API Key；语音润色同样支持自动回退复用已配置的 DeepSeek 供应商密钥。

### 修复与协议对齐 | Fixes and Protocol Alignment
- 修复 2.4.0 语音输入、AI 候选上文与 `/ai` 指令检测四项回归：按录音代次隔离已取消的陈旧语音回调与润色错误回调；修正连续输入 `//` 产生多余斜杠及组合快捷键吞掉缓冲 `/ai` 前缀的问题；修复 AI 联想与 Jev 选词请求组字前有效 UTF-16 宿主上文范围。（#401）
- Kotone 选区回复建议可取消、显式复制与 v1 协议对齐：新增非阻塞单调截止时间与请求取消机制，提供显式「复制」与「取消」按钮并允许生成中修改要求；对齐 v1 安全错误码（`paused`、`scenario_disabled`、`request_invalidated`、`model_quota_exhausted`、`model_rate_limited`）与 `needs_clarification` 状态校验。（#388, #402）

<a name="2.4.0"></a>
## 2.4.0 (2026-11-03)

### AI 候选 | AI Candidates
- 云端生成式「AI 联想」：打字停顿（300ms）后结合宿主上文与当前输入码，在候选窗首页末位异步追加带 `[AI]` 徽标的云端联想候选；支持数字键、鼠标点击与方向键高亮选中上屏，输入继续时自动取消陈旧请求。（#392）
- 判别式「Jev 选词」多项选择提权：打字停顿后基于上文语义从本地候选列表中智能挑选最匹配词条提权至首位并挂载 `[Jev]` 徽标，严格限定在本地候选集合内选择，零词表外幻觉。（#395）

### 语音输入 | Voice Input
- xAI Grok 云端 ASR 语音输入与非激活语音胶囊：新增按住说话、单击切换与空格免提锁定三种录音手势，16kHz 单声道内存 WAV 直传 xAI Grok 转写接口；悬浮非激活语音胶囊 HUD 实时显示声波振幅与转写状态，不抢占宿主输入框焦点。（#393）
- 个人词库热词自动提取与注入：自动从置顶词、自定义短语与高频用户自学习词中提取高优热词（UTF-8 800B 预算截断），随上文语境注入 xAI Grok ASR `prompt` 字段，提升专有名词与中英混输识别准确率。（#396）
- DeepSeek LLM 语音后处理润色：转写完成后可选经过 DeepSeek 非思考模式智能去除口水词、修正同音错字并补全标点；4.0 秒硬超时或网络异常时无感降级直接上屏原始转写结果。（#398）

### AI 写作辅助 | AI Writing Assistant
- AI 对话面板一键上屏与 `/ai` 指令呼出：AI 对话面板新增「一键上屏 / 替换选区」写回链路（IMK 直插 → AX 选区写回 → 剪贴板粘贴回退），支持打字中通过 `⇧K` 热键、状态菜单或空组字下连续键入 `/ai` 直接呼出。（#394）
- 窗内双候选多风格润色与快捷回复模板：AI 写作面板内嵌「润色」与「快捷回复」模式，支持保持原意、更正式、更精简、扩写润色 4 种风格双候选对照（含字数变化徽标与 `[1]`/`[2]` 快捷键一键上屏）及 6 类场景快捷回复模板。（#397）

### 测试与隔离 | Testing and Isolation
- 强化验收与单元测试隔离，防止浮动状态栏偏好、Agent 接入开关及验收数据写入日常输入法配置。（#389, #390, #391）

<a name="2.3.1"></a>
## 2.3.1 (2026-10-31)

### 修复 | Fixes
- 菜单栏图标显示修复：将菜单栏猫头鹰图标（`OwlMenuIcon.svg` / `OwlMenuIcon.pdf`）从 SVG `<mask>` 改为纯矢量 `evenodd` 复合路径，修复 Cairo 导出的嵌套 `/SMask` 位图遮罩在 macOS CoreGraphics 下渲染为空白的问题。
- 完整词库跨代次升级修复：解决从老版本（如 v1）升级到当前版本（v4）时，设置页误报「资源文件缺失：files/msime-wubi.db」且点击重试无法完成准备与启用的死锁问题；旧代次不再阻塞新词库准备，升级后自动清除不可用的旧回退目标。

<a name="2.3.0"></a>
## 2.3.0 (2026-10-31)

### 架构与核心 | Architecture and Core
- 业务核心全面迁入 Rust：将偏好设置、词库自学习、输入习惯、按键组合与配对、候选排序、AI 调度及 Agent 协议全部移入 Rust `owl-app-core` 内核，Swift 仅作为 macOS 原生 UI 与系统适配层，降低跨进程与跨语言状态开销。
- 架构防线锁死：彻底清除了伪文件系统调用与临时会话绕路，实现 100% 纯业务所有权隔离。

### 选区工具与 AI | Selection and AI
- 新增 Kotone 选区智能回复建议：在选区菜单中提供可选的 Kotone 本地回复建议，支持不同语气风格生成与一键替换。

<a name="2.2.1"></a>
## 2.2.1 (2026-10-30)

### 修复 | Fixes
- 开启快速发送快捷键后，猫头鹰忙碌时可能让所有 App 的打字卡住，即使切换到 ABC 也一样。快捷键监听现在在独立线程运行，不再拖慢或吞掉按键。

<a name="2.2.0"></a>
## 2.2.0 (2026-10-29)

2.1.1 只出过安装包、没有发布；它的全部改动并入本版，列在下面。

### Agent 接入 | Agent access
- 新增随 App 安装的 `owltype-mcp`：支持 MCP 的 Agent（如 Antigravity CLI）可以读取猫头鹰状态、列出并填写你选中开放的模板，并把文字交给猫头鹰上屏。上屏前先弹出预览，由你确认才写入原来的输入框。
- 设置里新增「Agent 接入」页，默认关闭；打开后只接受同一开发者签名的辅助程序连接，并保留一份不含正文的调用记录。

### 模板与快捷片段 | Templates and snippets
- 在参数窗口里确认的模板会写回原来的输入框，`{cursor}` 放到指定位置；按 Esc、关闭窗口或取消都不会写入，输入码也不再漏进文档。

### 设置 | Settings
- 「键盘输入」只保留输入方式、中英文与初始状态、模糊拼音和完整词库四张卡片，其余设置原样收进底部折叠的「高级」。「快捷键设置」把翻页键和快速选词合并为「翻页与选词键」。
- 翻页默认值对齐水杉：逗号句号翻页默认打开，左右中括号翻页默认关闭；改过的保持原值。
- 去掉不再起作用的自定义 Rime 方案兼容检查卡片和自动应用状态卡片；应用失败时仍会提示。

### AI | AI
- 云端请求被拒绝时说明原因，例如 API Key 无效、账户余额不足、型号未开通，不再一律显示「请求失败」。

### 词库与资源 | Dictionaries and resources
- 水杉词库更新到 dict-v2.0.39；更新后原有学习记录和置顶保留。五笔码表随 App 全量安装。
- 旧的 Rime 运行库、子模块和构建路径全部移除，输入只走 Rust 内核。

### 2.1.1 的改动 | Changes from 2.1.1

#### 输入引擎 | Input engine
- 普通拼音对齐水杉输入法 0.55.0：随包带上它的完整官方词库、候选模型和默认配置，组句、候选顺序、翻页和上屏与水杉一致。例如 `tadefangjian` 不再首选「塔德房间」，而是「它的房间」这类常用说法。
- 双拼和自定义双拼、简繁输出、标点和括号引号自动补全、中英混输、纠错与模糊音、停顿后的候选重排、部分选词和编辑也按水杉的规则处理。
- 选词学习与删词（Ctrl-Option-Shift+数字，或候选菜单中的删除）按水杉方式调频，重启后保留。
- 五笔 86 和 98 改用水杉官方码表（126,078 / 135,372 条），五笔 98 可以完整输入。纯五笔、五笔拼音混输、四码唯一候选自动上屏、第五码将首选上屏、编码提示、z 通配和 z 临时拼音反查都与水杉一致；86 和 98 的学习分开记录，重启后保留。
- 五笔不再混入旧版拼音方案带来的自定义短语，只打 `i` 时不再先出「一」「以」。
- 普通候选默认不再插入快捷短语，与水杉新装默认一致。需要时在 设置 →「键盘输入」打开「普通候选中显示快捷短语」；输入大写 K 调用快捷短语、模板和 AI 的方式不变。
- 没改过候选个数的，每页候选从 8 个改为水杉默认的 6 个；改过的保持原值。
- 修复启用完整词库后 emoji 候选不出现，以及搜狗、紫光双拼下 `;` 处理不对的问题。

#### 界面 | Interface
- 新增浮动输入状态栏：跟随皮肤配色、可以拖动，显示当前方案、中/英、标点、全半角和简/繁。右键可隐藏，从输入法菜单「显示浮动状态栏」恢复。

#### 词库与资源 | Dictionaries and resources
- 词库和模型的更新、回退沿用完整代次切换，用户学习记录跟随新代次保留。随包加入来源和许可明确的颜文字表。

<a name="2.1.0"></a>
## 2.1.0 (2026-10-26)

### 输入引擎 | Input engine
- 默认输入与配置路径迁移到 Rust 内核，替换旧 librime 运行时；全拼、双拼、五笔和中英混输沿用现有输入界面。
- 加入五笔 86、五笔拼音混输、错音容错、英文混输和快捷片段候选，并校正候选顺序、简繁输出与标点操作。

### 词库、资源与迁移 | Dictionaries, resources, and migration
- 完整词库的下载、校验和事务激活迁移到 Rust 资源代次：新一代准备好后再切换，保留上一代供恢复。
- 旧版 Rime 用户词频与置顶可导入 Rust 用户数据记录；迁移前保留原快照，遇到不支持或不完整的数据会在清单中列出，失败时回滚。
- 随包固定两套本地候选重排模型及来源、许可和 SHA-256 清单；推理在本机完成，本候选不宣称模型效果或实机体验已经验收。

### 兼容与保留 | Compatibility and existing features
- 皮肤、候选窗、快捷片段、划词工具箱及既有设置继续保留。
- 外部 `.schema.yaml` / `.custom.yaml` 只读审计；其中的 Lua 或自定义 Rime schema 不会被静默执行，而是在兼容报告中列为不可用。内置 rime-ice 的日期、农历、Unicode 和表达式能力由 Rust 原生等价实现。

### 安装与更新 | Installation and updates
- 修复更新后误报「安装后的会话自检未通过」：猫头鹰明明在正常运行，弹窗却说「运行中的猫头鹰不在 /Library/Input Methods（）；运行中的版本为 ，预期 2.0.20」。自检改为从系统内核读取运行中猫头鹰的路径、从它的安装包读取版本，不再解析 `lsappinfo` 的输出（有的 Mac 上从中读不出这两项）。弹窗前的重新探测也修好了：2.0.20 的重探看不到正在运行的猫头鹰自己，总是报「没有运行中的猫头鹰进程」，所以正常时也照样弹窗。(#207)

<a name="2.0.20"></a>
## 2.0.20 (2026-10-22)

### 安装与更新 | Installation and updates
- 「安装后的会话自检未通过」弹窗前先重新探测一次：猫头鹰已正常运行就不再打扰；仍有问题才提示，并写明当时失败在哪一步、为什么（例如没有运行中的猫头鹰进程、运行中的版本不对、输入源未启用）以及刚才重探看到什么。安装器对话框和 `/var/log/install.log` 里 `INSTALL_SESSION_FAILED` 之后多一行 `INSTALL_SESSION_DIAGNOSIS`；设置 → 诊断支持包新增「安装自检」一节，记录最近一次失败的阶段、原因、探测结果和处置状态，下次自检通过即清除。(#207)

<a name="2.0.19"></a>
## 2.0.19 (2026-10-21)

### AI 供应商 | AI providers
- 保存百炼 Workspace 支持填写新 API Key，换源档案与密钥引用整批保存；同源档案保留原密钥，失败时保留原配置和输入。

### 划词 | Selection
- 修复 DeepSeek 联网其实没在搜：V4.1 Flash 收下内置搜索工具却不搜，凭记忆作答并附上像样的链接。任意提问与来源核验的联网改为先调用 DeepSeek 搜索接口取回网页，再由 `deepseek-flash` 依据结果作答或判断，几秒内返回，不用 Pro。任意提问的回答末尾按 `[序号]` 列出引用的网页，网址只来自检索结果；来源核验把 DeepSeek 与豆包的结果按网址合并。搜索接口按次计费（每千次 5 元）。

<a name="2.0.18"></a>
## 2.0.18 (2026-10-21)

### 安装与更新 | Installation and updates
- 修复首次安装时报「INSTALL_SESSION_FAILED: selfCheckTimedOut」：等你在「允许启用输入法」对话框点「允许」的时间不再计入安装自检，最多等 2 分钟；一直没有允许时会明确提示去点「允许」或在系统设置添加猫头鹰，再点「安装」即可恢复（以前重试也会再次超时）。安装时也会结束其他位置残留的猫头鹰进程。

### 划词 | Selection
- 「来源核验」改为先用豆包搜索（Global 版接口，与 `doubao-search` 命令行工具相同）取回网页，再交给默认供应商对照判断并按 `[序号]` 标注来源；不再依赖 OpenAI、千问的内置联网，默认用 DeepSeek 或 MiniMax 也能核验。需要在 设置 → AI →「来源核验 · 豆包搜索」填写联网搜索控制台「按量后付费」的 API Key（方舟模型 Key 不能用）；之前存过豆包搜索 Key 的会直接沿用。
- 「来源核验」也用 DeepSeek 内置联网搜索：配有 `deepseek-v4-flash` 的 DeepSeek 供应商时，DeepSeek 自己联网检索并判断，配了豆包搜索则把豆包结果一并交给它，来源合并展示；只配 DeepSeek、不填豆包搜索 Key 也能核验。DeepSeek Key 失效或欠费时换下一个 DeepSeek 档案，都不可用再退回「豆包搜索 + 默认供应商」。

### AI 供应商 | AI providers
- 保存百炼 Workspace 时，若任一 Qwen 档案需要更换地址来源，整批保持原配置并提示重新填写 API Key，避免旧密钥被带到新地址。

<a name="2.0.17"></a>
## 2.0.17 (2026-10-21)

### 安装与更新 | Installation and updates
- 修复安装时报「授权步骤失败：INSTALL_FILES_FAILED … Info.plist 不存在」：`/Library/Input Methods/Owltype.app` 只剩一个空目录（例如之前没删干净）时，安装器不再把它当成更新，而是把这个残缺目录移到安装器自己的保留目录，然后按首次安装装好并启用输入法。

### 设置 | Settings
- 已下线供应商留下的档案，在设置里编辑保存后按自定义供应商工作，之后可以设为默认；未保存前点「设为默认」会提示先编辑保存。更换供应商地址时必须重新填写 API Key，「拉取最新」和「验证连通性」同样遵守。

### 任意提问 | Ask Anything
- 联网搜索只走 DeepSeek 内置搜索（需配置 DeepSeek 供应商并使用 `deepseek-v4-flash`）；移除豆包、百炼、Serper、MiniMax 四个独立搜索服务及其设置项，千问、豆包、OpenAI 不再承担任意提问的联网。来源核验不受影响。

### AI 供应商 | AI providers
- MiniMax 预设改用正式版 `MiniMax-M3.1-Flash`，只走国内站 api.minimax.cn；型号列表为 M3.1-Flash 与 M3，去掉 M2.7-highspeed。已保存的 `-Preview` 档案继续按低思考强度工作。

<a name="2.0.16"></a>
## 2.0.16 (2026-10-20)

### 安装与更新 | Installation and updates
- 修复输入法菜单里出现两个「猫头鹰输入法」（其中一个是旧图标）：安装过程的临时副本不再放在 `/Library/Input Methods`，更新成功后随即清掉；旧版本留下的这类目录会在这次更新时移出并从系统登记里注销。
- 安装盘新增「修复猫头鹰.command」：仍看到两个猫头鹰或旧图标时双击运行，会清理多余副本和登记、重启输入法菜单，不动个人数据。
- 卸载会一并清理多余副本和系统登记；`--keep-data` 保留词库和偏好设置，方便重装。

<a name="2.0.15"></a>
## 2.0.15 (2026-10-20)

### 中英混输 | Mixed Chinese and English
- 参照水杉输入法调整英文候选位置：英文不再按权重和拼音竞争。打 `di`、`nihao` 这类完整拼音时第一页全是中文，英文排在中文之后；只有输入拼不成拼音且英文词正好等于输入（如 `hello`、`github`）时英文才排第一；其余情况第一个英文在第二位。候选只调整顺序，不删减。

### 菜单栏 | Menu bar
- 输入法菜单栏图标改为站在橄榄枝上的侧身猫头鹰。

### 任意提问 | Ask Anything
- 联网搜索服务中的 Perplexity 档换成 Serper（Google 搜索，google.serper.dev），需在设置里填 Serper 的 API Key；原先选了 Perplexity 的会回到默认的豆包搜索。

<a name="2.0.14"></a>
## 2.0.14 (2026-10-11)

### 安装与更新 | Installation and updates
- 安装和更新改为暂存后原子替换，再恢复用户输入会话；不再因版本变化或固定超时建议注销。
- 更新保持原选中输入源，减少安装后猫头鹰从菜单消失的问题。
- Sparkle 安装收尾使用专用应用启动接口，修复已复现的“Updater 被阻止修改 App”通知；从旧版发起的首次更新仍使用旧辅助进程，后续更新才使用修复。
- 其他安装入口与平台的剩余验收在 #204、#205 跟踪，不将本机结果视为所有平台保证。

### 设置界面 | Settings
- 快捷片段编辑器底部操作栏统一页面背景、主题保存按钮和辅助按钮样式。

<a name="2.0.13"></a>
## 2.0.13 (2026-10-08)

### AI 请求与输入体验 | AI requests and input experience
- Gemini 3.8 Flash 的划词改写、结构化表达和问答请求移除已弃用的温度参数，保持现有思考策略。
- 短拼音编码优先展示中文候选，保留中英文混输能力。
- 应用输入模式记忆改用与其他设置一致的开关行。

<a name="2.0.12"></a>
## 2.0.12 (2026-10-02)

### 设置与划词体验 | Settings and selected-text tools
- 键盘设置集中处理配置保存、编译和输入会话刷新，保留正在输入的组字；快捷片段恢复未完成时先阻止配置写入。
- 润色、提示词优化、任务书与规范排版统一确认、取消及回填流程，取消后的结果不再继续显示预览或回填。
- 快捷片段的「全部／提示词」筛选改为主题适配的中性底色与选中块，保留筛选功能和无障碍名称。

<a name="2.0.10"></a>
## 2.0.10 (2026-10-01)

### 更新签名恢复 | Update signing recovery
- 更换发布电脑后重建猫头鹰专属更新签名密钥。2.0.9 及更早版本需手动下载安装本版一次，此后继续自动更新。
- 新版使用独立 v3 更新通道；旧 v2 通道保持原状，不向旧版发送无法验证的新签名安装包。

### MiniMax 模型与联网搜索 | MiniMax models and web search
- MiniMax 新建配置默认使用 M3.1 Flash Preview，支持 M Plan / Token Plan 订阅 Key；已有配置保留所选模型。
- M3.1 默认使用低思考强度，适配润色、提示词优化、任务书与任意提问；保留 M3 关闭思考和 M2.7-highspeed 选项。
- 增加 MiniMax 国内站搜索服务，可将带摘要的网页结果交给当前默认模型作答。
- 修正 MiniMax 连通性验证的输出预算，分离思考与正文，并保留结构化输出的本地校验。

<a name="2.0.9"></a>
## 2.0.9 (2026-09-28)

### 快捷片段 | Snippets
- 将快捷短语和提示词助手合并为一个「快捷片段」设置入口，提示词可在统一库内筛选。
- 统一输入法菜单及快捷键设置名称，原有提示词快捷键保留为可选的提示词筛选入口。
- 保留现有片段、模板参数、Raycast JSON 导入与原生备份导出恢复，无需再次迁移数据。

<a name="2.0.8"></a>
## 2.0.8 (2026-09-27)

### 快捷短语模板库 | Snippet template library
- 快捷短语与提示词合并为同一个模板库：标题与正文分开，正文保留换行、Tab 和缩进；支持标签、置顶、全文搜索和完整结果预览 (#175)
- 模板可带入剪贴板文本、日期时间和命名填空参数（必填、默认值、预设选项），预览与插入使用同一份材料，确认后只插入一次、不会替你按发送键 (#175)
- 旧短语和提示词在启动时自动迁移，保留编码、分类和变量含义；数据损坏或冲突时保留原件并提示 (#175)
- 支持导入 Raycast Snippets JSON，提交前列出新增、重复与冲突条目；支持原生备份导出与恢复 (#175)
- 可选的输入中自动展开：按条目开启触发词，支持立即展开或分隔符确认、按应用关闭、指定展开后的光标位置 (#175)

### 菜单栏图标 | Menu bar icon
- 菜单栏图标重绘为 22×16 实心猫头鹰徽章，与系统输入法图标同一格式，随菜单栏深浅自动反色 (#174)

### 稳定性修复 | Reliability fixes
- 修复开发构建被直接运行时抢占输入法连接、导致已安装的猫头鹰收不到按键、候选窗不出现的问题：只有安装在「输入法」目录的副本才会作为输入法启动 (#175)
- 模板迁移未完成时仍正常启动 Rime、继续打字，只暂停重新部署 (#175)

**Full Changelog**: https://github.com/semantic-craft/owltype-macos/compare/2.0.7...2.0.8

<a name="2.0.7"></a>
## 2.0.7 (2026-09-11)

- 更新百炼默认模型为 Qwen 3.8 Flash（`qwen3.8-flash`），沿用 Responses 联网搜索与来源提取。
- 更新默认模型为 DeepSeek V4.1 Flash（`deepseek-flash`）和 Gemini 3.8 Flash（`gemini-3.8-flash`）。
- DeepSeek V4.1 Flash 的生成和连通性验证使用 Responses API；该型号不提供内置联网搜索，不进入搜索顺位。
- 增加 Gemini 3.8 Flash 连通性验证的 token 预算，容纳模型思考输出。

<a name="2.0.6"></a>
## 2.0.6 (2026-09-09)

### 候选布局优化 | Candidate layout improvements
- 收紧拼音音节分隔和横排候选间距，保留候选内边距与独立翻页控件间距
- 多行候选共享列宽，不同词长、注释和来源标签也能按列对齐；翻页与展开控件移至底部
- 排列方向统一命名为「多行」，更新设置说明

**Full Changelog**: https://github.com/semantic-craft/owltype-macos/compare/2.0.5...2.0.6

<a name="2.0.5"></a>
## 2.0.5 (2026-09-02)

### Codex 符号输入优化 | Codex symbol input improvements
- 中文模式按 Shift+4 时同时提供 ASCII 美元符号 `$` 与人民币符号 `¥`，便于直接输入 Codex 的 `$skill` 调用语法，同时保留人民币输入 (#156)
- 单独提交 `$` 后自动切换到英文模式，方便继续输入 skill 名称；`¥`、金额文本和普通文本不改变当前模式 (#156)

**Full Changelog**: https://github.com/semantic-craft/owltype-macos/compare/2.0.4...2.0.5

<a name="2.0.4"></a>
## 2.0.4 (2026-08-31)

### Codex 光标定位修复 | Codex caret positioning fix
- 修复 Codex 等 Electron/Chromium 宿主中候选窗偶发停在上一处编辑位置的问题：宿主第一次异步返回的光标坐标仍可能过期，现在候选窗可见期间会随每次内容更新继续校正，同时保持原生 AppKit 宿主行为不变 (#154)

**Full Changelog**: https://github.com/semantic-craft/owltype-macos/compare/2.0.3...2.0.4

<a name="2.0.3"></a>
## 2.0.3 (2026-08-22)

### 五笔全新安装修复 | Clean-install Wubi fix
- 修复没有活动输入框时选择五笔会静默吞掉缺词库错误的问题；现在会进入既有的知情说明与完整词库下载流程
- 切换失败时不再高亮未生效的五笔方案或误报“已切换成功”，并避免较早的失败提示覆盖用户后续选择
- 诊断工具正确区分安装包内置的清洁室种子与用户授权下载的完整词库，不再把正常的五笔安装误报为安装物陈旧

**Full Changelog**: https://github.com/semantic-craft/owltype-macos/compare/2.0.2...2.0.3

<a name="2.0.2"></a>
## 2.0.2 (2026-08-22)

### 更新安全与发布可靠性 | Update security and release reliability
- 完成 Owltype 独立 Sparkle 信任域切换：2.0.2 起更新包只使用 Owltype 新密钥签名，只发布到永久 `owltype/v2/appcast.xml`；旧桥接 feed 固定停在 2.0.1
- R2 大文件改为标准输入流式上传，避免命令报告成功但对象实际缺失
- 后续版本的源码发布门要求一次性 Sparkle 过渡策略从 Git 索引和工作树中彻底消失，并拒绝符号链接绕过

**Full Changelog**: https://github.com/semantic-craft/owltype-macos/compare/2.0.1...2.0.2

<a name="2.0.1"></a>
## 2.0.1 (2026-08-21)

### 改名收口 | Rename closeout
- 删除首启 Famo 数据迁移、旧路径读取回落及迁移收据；Owltype 现在只读写自己的数据、defaults 和 Keychain 身份
- 加固安装包的 root 脚本状态目录与延迟任务，消除共享临时目录中的符号链接竞态和安装状态伪造
- GUI 与脚本卸载器会先停用输入源，并删除安装状态及 PackageKit receipt，避免幽灵输入源与假安装状态
- 产物身份门新增主 Mach-O 硬身份扫描，编译进可执行文件的旧 bundle/path/connection 字面量不再漏检

### 更新安全 | Update security
- App 改读 `https://downloads.responsay.com/owltype/v2/appcast.xml` 并内嵌 Owltype 独立 Sparkle 公钥。2.0.1 更新包仅为让已安装 2.0.0 跨过信任桥而用旧钥签署一次；旧 feed 固定停在 2.0.1，2.0.2 起只更新新 feed、只用新钥

**Full Changelog**: https://github.com/semantic-craft/owltype-macos/compare/2.0.0...2.0.1

<a name="2.0.0"></a>
## 2.0.0 (2026-08-21)

### 改名 | Rename
- **法墨输入法正式改名为「猫头鹰输入法」（Owltype）**。这是一次彻底改名，不保留任何兼容层：App 名（`Owltype.app`）、bundle id（`im.owltype.inputmethod.Owltype`）、两个输入源 ID、安装路径、用户数据目录（`~/Library/Application Support/Owltype`）与自动更新源（`responsay.com/owltype/`）全部换新
- **1.x 不会自动更新到 2.0.0**。旧版的 Sparkle 仍指向已冻结的旧 feed，我们不在旧 feed 上发桥接更新——跨 bundle id 的自动迁移本身是风险面。请手动切换，顺序不能乱：
  1. 先退出 Karabiner-Elements（运行中重装输入法会触发它的已知崩溃，导致全键盘失灵）
  2. 运行旧版安装包里的卸载脚本移除法墨
  3. **注销并重新登录**（输入源真存储在系统会话层，只有注销或重启能清干净）
  4. 安装 2.0.0，在「系统设置 → 键盘 → 输入法」里加入「猫头鹰输入法」
  5. 重新授予辅助功能与 Apple 事件权限——bundle id 变了，旧授权全部失效，这是预期而非故障
- **用户数据首启自动迁移**：旧的 `Application Support/Famo` 目录整体**复制**（不是移动）到新目录，快捷短语库、提示词库、rime_ice 自学习词库与偏好设置一并接过来；迁移幂等，旧目录原样保留，确认无误后再自行删除

### 更新与分发 | Updates
- 自动更新改读 `https://responsay.com/owltype/appcast.xml`；安装包、DMG 与逐版对应源码归档同步迁到 `owltype/` 路径。Sparkle 的 EdDSA 更新公钥**没有轮换**，签名身份与公证凭据也未变动

**Full Changelog**: https://github.com/semantic-craft/owltype-macos/compare/1.6.3...2.0.0

<a name="1.6.3"></a>
## 1.6.3 (2026-08-18)

### 更新与分发 | Updates
- 自动更新和对应源码改由 `responsay.com` 发布：Sparkle appcast 指向按构建号固定的签名公证更新包，官网下载入口与同一版本的安装包、DMG、源码归档一起切换。开发仓库保持私有，不再把 GitHub Release 写进 appcast。

**Full Changelog**: https://github.com/semantic-craft/owltype-macos/compare/1.6.2...1.6.3

<a name="1.6.2"></a>
## 1.6.2 (2026-08-17)

### 主要功能更新 | Major Updates
- 在 Cursor 等 Electron 应用里打字，候选窗现在会跟着光标走。以前只认一份手工名单（VS Code、Slack 等），Cursor 这种 ToDesktop 打包的应用不在名单里，同步查到的光标位置是旧的，又没有第二次修正，窗就钉在上一次的位置。现在改为看宿主包里是不是真带 Electron Framework，ToDesktop 家族也整族覆盖，以后新出的 Electron 应用不用再往名单里加 (#138)

**Full Changelog**: https://github.com/semantic-craft/owltype-macos/compare/1.6.1...1.6.2

<a name="1.6.1"></a>
## 1.6.1 (2026-08-12)

### 更新与分发 | Updates
- 补上 1.6.0 只修了一半的问题：如果**升级前你不在法墨上**（在英文键盘或别的输入法上），装完后输入菜单里会整个不列「法墨」——尽管它其实已装好、已启用、也能打字。根因与 1.6.0 那条同源：刷新输入菜单的动作抢在系统对新版本的最终注册之前，菜单代理拿到的列表快照漏掉了法墨；而 1.6.0 的延迟收尾只在「升级前正在用法墨」时才会走到刷新那一步，其余情况没有任何后续刷新 (#134)
  - 现在菜单刷新改为**无条件**在安装收尾边界执行：不还原选中态（不抢源的边界一点没动），但一定把菜单列表刷新一次；首装与开发直装同样覆盖
- 「输入菜单不列法墨」的自助诊断补上最后一级台阶：手动刷新菜单代理后仍然不列时，指引会明确告诉你注销重登即可。确实存在系统会话层拒收的形态——那时输入法本身一切正常（TIS 六层全绿、打字照常），用户态没有别的解法 (#135)

**Full Changelog**: https://github.com/semantic-craft/owltype-macos/compare/1.6.0...1.6.1

<a name="1.6.0"></a>
## 1.6.0 (2026-08-12)

### 更新与分发 | Updates
- 修复困扰多个版本的老问题：升级安装后法墨从当前输入法上掉下来，得手动切回（体感上「必须注销一次才正常」）。根因是 postinstall 里的切回动作抢在 PackageKit 对新 bundle 的最终注册之前——select 返回成功，最终注册落地时又被踢回英文键盘。现在改为安装收尾后的延迟还原：等本次安装的收据落盘这个可观察边界，再把法墨选回来并连续确认稳定；被踢到其它输入法（含鼠须管）同样还原 (#130)
  - 不抢源：更新前你在其它输入法上则完全不动；还原窗口内的重选有预算上限，失败也绝不影响安装本身
  - 全程可观察：`log stream --predicate 'eventMessage CONTAINS "famo-deferred-update-select"'`
  - 更新后「建议注销」的提示仍在：已打开的旧 App 需要重开（或注销）才能挂上新输入法服务，这是系统边界，与本次修复各管一段

**Full Changelog**: https://github.com/semantic-craft/owltype-macos/compare/1.5.21...1.6.0

<a name="1.5.21"></a>
## 1.5.21 (2026-08-11)

### 主要功能更新 | Major Updates
- “任意提问”现在走统一的 AI 路由：联网、流式回答、取消和来源署名的行为一致；只有上游明确拒绝配置时才会换下一个供应商，普通 400 不再把问题转发给别家 (#107, #113, #119)
- 提示词优化和任务书生成收敛到同一套结构化 drafting 链路，避免两处各自处理 JSON 约束与供应商路由 (#110, #115)
- 候选窗的水平、垂直、滚动布局收敛到同一套几何规则；字体、外观、尺寸、方向、分页与格式等设置也改为单一生命周期，设置后立即生效 (#108, #112, #114, #117, #118, #120, #122)

### 更新与分发 | Updates
- 发布链现在把 App、首装 PKG、更新 PKG、DMG、appcast 和对应源码绑定为同一个可验证 cohort；签名、公证、stapling、密钥泄漏检查和十项公开资产验收均为失败即停止 (#109, #111, #116, #121)

**Full Changelog**: https://github.com/semantic-craft/owltype-macos/compare/1.5.20...1.5.21

<a name="1.5.20"></a>
## 1.5.20 (2026-08-06)

### 主要功能更新 | Major Updates
- 候选窗的尺寸现在可以调了，四档：小 / 中 / 大 / **特大**。设置 → 候选显示，原来的「候选字号」相应改名「候选窗尺寸」 (#102)
  - 拨的是**整块窗口**，不只是字：候选字与面板留白一起缩放。此前留白是写死的，所以「大」只是把字撑大、边距不动，字快贴到边；「小」是小字配大边距、显得虚胖——想调的是窗格，能调的只有字
  - 新增的是「特大」这一档（候选字 28pt，面板比中档高约四成），给投屏、演示和嫌字小的场合。原有小 / 中 / 大三档的字号一个点都没动
  - **默认档（中）逐像素不变**：留白的换算以中档为锚，没动过这项设置的人升级后看不出任何区别
  - 已知变化：选了「小」或「大」的用户，字号不变但边距会跟着变（小更紧、大更松）——这正是这次要修的东西

**Full Changelog**: https://github.com/semantic-craft/owltype-macos/compare/1.5.19...1.5.20

<a name="1.5.19"></a>
## 1.5.19 (2026-08-02)

### Bug 修復 | Bug Fixes
- 候选窗里选中候选的那块色块，现在四条边都留白了，不再贴死面板边：此前横排下它直接坐在面板下沿（下边留白 0，左右却有 8），竖排下贴死左右两壁（左右 0，上下有 3–4）——同一块色块四条边不等距，看着像掉出了面板。这是 1.5.5「通栏圆角」里「出血到面板内壁」那半条的代价，现已撤销 (#97)
  - 留白取 5pt 不是随手定的：面板圆角 13 减去 5 正好等于色块自己的圆角 8，两条圆弧同心，四个角上的缝与四条边一样宽。将来换皮肤改了面板圆角，色块圆角会自己跟上
  - 竖排的候选文字位置与面板宽度分毫未动，只有色块往里收；横排面板窄 6pt、矮 3pt
  - 1.5.5 同时定下的「纯色 + 圆角 + 不要立体感」没有变，撤掉的只是出血
- 竖排候选窗里，点第一个候选的右端不再误触右上角的收起箭头：箭头的点击区比给它让出的净空还宽 7pt，那一小片正压在第一行的选中块上，点下去是收起面板而不是选词。顺带那个灰箭头也不再切进色块的右上圆角 (#97)
- 横排候选窗的输入串与第一个候选现在左对齐了：此前输入串在 14pt、候选文字在 16pt，差的这 2pt 在小面板上一眼看得见 (#97)

**Full Changelog**: https://github.com/semantic-craft/owltype-macos/compare/1.5.18...1.5.19

<a name="1.5.18"></a>
## 1.5.18 (2026-07-31)

### 主要功能更新 | Major Updates
- DeepSeek 全面走 Responses API，并且**现在可以联网搜索了**：划词润色、提示词优化、任务书、任意提问、验证连通性五条链路一起迁移 (#95)
  - 联网这一条单独开着模型的「深度思考」，与其余链路一律关思考的策略相反——不是偏好，是实测逼出来的：DeepSeek 的联网是多轮自主检索，关掉思考它会一直搜下去（实测一个问题搜 11~17 轮）最后一个字都答不出来，五个问题全军覆没；开着思考则五问全中，检索次数降到 3 次左右，回答也不再夹带「我来帮你搜索…让我整理一下」这类过程叙述
  - 自动挑选联网模型时**通义千问仍然优先**：同样五个问题实测，DeepSeek 给出的可点击来源中位只有 1 条，通义千问是 24 条，而回答窗口的来源标注全靠它。想固定用 DeepSeek 联网，在设置里把「联网模型」显式选成它
  - 划词润色、提示词优化、任务书这三条要 JSON 的技能，把旧接口时代就有的「只准回 JSON」约束一并带到了新接口上——这项约束在百炼与豆包迁移时曾被丢掉，DeepSeek 这次保住了
  - `deepseek-v4-pro`（深度改写用的型号）暂时留在旧接口：DeepSeek 官方注明它 2026 年 8 月初才支持新接口，现在发过去会被直接拒绝。配着 pro 的档案在联网顺位里会被如实跳过，而不是发出去换一个错误
- 阿里云百炼全面转 Responses API，旧 `chat/completions` 回退不再兼容 (#94)
  - **行为变化，升级前请看**：百炼档案里配了非 qwen 型号（例如百炼上托管的 `deepseek-*`、`kimi-*`）时，这条链路现在会**真的报错**，而不是像以前那样静默换回旧接口。官方 Responses 文档只列 Qwen 系列，上游拒绝时那句原话会由「验证连通性」原样显示给你
  - 之所以宁可报错也不静默回退：以前那条回退路径是在说一条已被判定为不兼容的旧协议，还当成功——你看不见任何异常，只是在用一条随时会断的链路

### Bug 修復 | Bug Fixes
- 「搜索服务 API Key」已经存过时，输入框占位符改显「已设置」：此前是空框，看起来像没存上，容易让人再重填一遍 (#91)

### 更新与分发 | Updates
- 新增发布后校验闸：每次发版后会打用户实际轮询的那条更新地址，断言首条就是本版、更新包能下载且字节数与订阅源逐字相符。这道闸专门盯两种本地检查看不见的静默死法——Release 误标成预发布时 GitHub 会悄悄回退到上一版，漏附订阅源文件时永久链接 404 而 Sparkle 不报任何错 (#90)
- 隐私说明补上〈自动更新〉一节：如实写明检查与下载的对端、请求携带与不携带的内容（系统画像未启用）。此前隐私说明对更新检查只字未提 (#90)

**Full Changelog**: https://github.com/semantic-craft/owltype-macos/compare/1.5.17...1.5.18

<a name="1.5.17"></a>
## 1.5.17 (2026-07-31)

### 主要功能更新 | Major Updates
- 云端 AI 的出厂型号换档：百炼默认从 `qwen3.7-flash` 改为 `qwen3.7-plus`，型号下拉只留 `qwen3.7-plus`（默认基线）与 `qwen3.7-max`（高质量档）；豆包预设从 `turbo` 换成 `doubao-seed-2-1-pro-260628` (#88)
  - 换档的直接原因是保真：Flash 实测把「他**可能撤销**合同」润成「或许**解除**该合同」——撤销与解除在法律上是两种效果，这类改动用户不逐字比对根本看不出来。同一套用例在 Plus / Max / 豆包 Pro 上连跑三轮，两个候选逐条保真，无一次改动作词
  - 代价是划词技能的交互耗时从约 0.56 秒升到约 1.2–1.5 秒（三轮中位），仍在「一秒出结果」的手感区间内；换来的是不会悄悄改写你原文的法律动作与确定度
  - Flash 不再是内置推荐或质量基线，但**没有**被禁用：在「自定义供应商」里手工填型号，或用「拉取最新」从 `/models` 里选，照旧可用
- 豆包全面走火山方舟 Responses API：与百炼同一条链路，请求恒带 `store=false`（不把你的选中文本留在服务端）与 `thinking.type=disabled` (#88)
  - 方舟的 Responses 默认开思考且默认存响应——官方示例里回一句「你好呀」都要先烧 211 个推理 token。关掉后短技能秒回，长产出（任务书）也稳定在 19 秒左右，不再逼近 60 秒硬超时
  - 「验证连通性」按钮同步走 Responses：此前它验的是旧 chat 端点，验通了不代表你选的型号在实际链路上能用

### Bug 修復 | Bug Fixes
- 「规范排版」在部分模型上会假装干了活：把原文原样退回来。内容指纹护栏只拦「改字」，对「一个字没动、也一行没拼」是放行的，于是那次调用白花钱，用户只看到排版没生效 (#88)
  - 提示词现在把判据写死：单个换行一律是硬换行、必须拼回；只有空行才是段落分界。评测也补了对应的门，原样返回直接判失败
- 「提示词优化」会产出一份「要求对方再写一份提示词」的元提示词，拿去用等于空转一轮；同时会把草稿里的使用者称谓（如「研究助理」）泛化成「研究团队」，丢掉「为谁做」这个要素 (#88)
- 「任务书」会替你把没提过的技术栈定下来（在〈边界〉里写「如 Python/Java」），看起来像已定的约束；现在技术选型既不推断也不反问，只在〈未知〉里列一条「未指定」等你裁决 (#88)
- 「来源核验」优先给一手官方来源（发布机关、法院、政府官网、法规公报），确实没有时才用权威转载并注明；此前常拿聚合站或百科转载充数，而用户要跳查的恰恰是发布机关自己怎么说 (#88)
- 「辅助检索」的方案控制在约 500 字内分要点给出：此前会展开成长篇解释，最慢一次 16.5 秒——检索方案本来就是拿来复制的，不是拿来读的 (#88)

**Full Changelog**: https://github.com/semantic-craft/owltype-macos/compare/1.5.16...1.5.17

<a name="1.5.16"></a>
## 1.5.16 (2026-07-29)

### Bug 修復 | Bug Fixes
- 出厂 app 的文件清单此前对不上它所描述的那个 app：清单在签名之前就算好了，而签名会重写全部 12 个原生二进制、公证盖票又往包里再写一个文件——拿它去校验下载到的 app，15 个文件全部报错。现在清单改在签名 + 公证 + staple **之后**生成，随 Release 单独发布，校验真能通过 (#81)
  - 清单不再放在 app 包内：放在包内等于「盘点自己」，结果会随跑了第几次而变。1.5.14 那份清单里记的甚至是**上一版**的公证票——公证票能扛住重签、在构建目录里跨版本存活
  - 校验方式：从 Release 下载 `OWLTYPE-FILE-MANIFEST.sha256`，然后 `cd Owltype.app && shasum -a 256 -c <该文件>`
  - 源码包 `OWLTYPE-SOURCE-PROVENANCE.txt` 里的 `app-manifest` 现在确实指向出厂那份清单；此前记的哈希在任何出厂产物里都不存在
  - 归档源码前会复核盘点没过期（记录的 commit 必须等于当前 HEAD、清单必须仍吻合包内实际内容），避免出现「今天的源码配昨天的二进制」
- 本版对输入法本身的行为没有任何改动

**Full Changelog**: https://github.com/semantic-craft/owltype-macos/compare/1.5.15...1.5.16

<a name="1.5.15"></a>
## 1.5.15 (2026-07-29)

### 主要功能更新 | Major Updates
- 皮肤增加第 9 套「怀德纳红」（哈佛大学配色）(#77)
  - 取色自哈佛自家品牌规范，官方色逐字节照搬四支：Crimson #A51C30 作选中胶囊、Black #1E1E1E 作正文墨、Parchment #F3F3F1 作卡片、Mortar #8C8179 作辅助墨——正是哈佛红砖配灰浆的「brick and mortar」
  - 命名循胡佛红（Hoover Tower）的地标建筑法，而不是纽约紫 / 黑文蓝的城市法：哈佛所在的 Cambridge 中译「剑桥」在中文里几乎专指剑桥大学，叫「剑桥红」会被读错，故取哈佛园正中心的列柱大馆 Widener Library 定名
  - 三套红靠纸面分家：荔园红暖羊皮纸、胡佛红冷蓝灰、怀德纳红中性灰白纸配暖灰墨

**Full Changelog**: https://github.com/semantic-craft/owltype-macos/compare/1.5.14...1.5.15

<a name="1.5.14"></a>
## 1.5.14 (2026-07-29)

### Bug 修復 | Bug Fixes
- 五笔用 `z` 切临时拼音查字时，候选右侧重新显示五笔编码：那串注释并不是拼音，而是法墨拿候选字回五笔词典反查出来的编码——「打拼音顺带把码认下来」正是这一路的练习价值。此前它被「候选编码提示」那个开关连带抹掉了（出厂默认关着），现在两者解耦：编码提示只管五笔本身那一路，z 反查的编码恒显，也不多加一个开关 (#70)
  - 单字会一次列出简码与全码（如 `你` → `wq wqi wqiy`），这是反查的原生行为，没有过滤

**Full Changelog**: https://github.com/semantic-craft/owltype-macos/compare/1.5.13...1.5.14

<a name="1.5.13"></a>
## 1.5.13 (2026-07-29)

### 主要功能更新 | Major Updates
- 「任意提问 · 联网搜索」的搜索服务多一档「阿里云百炼」：此前两档（豆包搜索 / Perplexity）都要另去开一个搜索账号、单独买一把 Key，而这一档直接用你在上面「供应商」里已经填过的百炼 Key——配的是 DeepSeek 也照样能联网，因为检索和作答本来就是两件事 (#72)
  - 代价如实说在设置页里：百炼取回的来源只有标题和网址、不带正文摘要，接地效果弱于豆包搜索的整段摘要；想要更好的检索质量仍推荐豆包搜索
  - 检索这一跳做了减法：只取来源、丢掉模型顺带写的那段答案，实测从 8.7 秒降到 2.5 秒，而取回的来源条数一条不少
- 联网搜索开启后改为**强制检索**：此前是模型自己判断这一问要不要联网，它决定不搜时你拿到的其实是训练记忆，回答窗却已经标着「已联网」。宁可没有联网，不要假的联网 (#72)
- 供应商配置多一个「验证连通性」按钮，就在「拉取最新」旁边：拿当前这组端点 + 模型 + API Key 真发一次最小请求。它补的是「拉取最新」证明不了的那一段——模型列表拉得到，不代表你选的那个型号这个端点真的服务，实测撞到过同一把 Key 拉列表一切正常、换成某个型号就是 400 (#72)
  - 失败时会把服务商的原话一起显示出来，并直说下一步该动哪里：401/403 多半是 Key，400/404 多半是型号或端点不匹配
- 阿里云百炼的模型下拉从只有一个型号补到 3.7 全系（qwen3.7-plus / 3.7-flash / 3.7-max，以及 3.6-flash），新建档案默认用 qwen3.7-plus (#72)
- 皮肤增加第 8 套「黑文蓝」（耶鲁大学配色）(#69)

### 改进 | Improvements
- 划词润色 / 提示词优化 / 任务书三条链路统一关闭隐藏思考：此前提示词优化与任务书对通义千问是刻意保留思考的，理由写着「长产出质量优先」。实测推翻了这个判断——同一份草稿，任务书从 54 秒降到 17 秒、提示词优化从 41 秒降到 8 秒，而产出不但没变差，任务书反而更具体。原来那 54 秒离 60 秒硬超时只剩 6 秒，复跑就摸到过 55 秒，随时会被掐断 (#71)
- 快捷短语的内置示例更新：Qwen Code 换成 Qoder，去掉 Antigravity (#68)

### Bug 修復 | Bug Fixes
- 在阿里云百炼上使用它托管的 deepseek-* 型号时，关思考发的是百炼不认识的字段，等于没关：现在按你档案里的供应商来决定字段方言，而不是只看模型名前缀 (#71)

**Full Changelog**: https://github.com/semantic-craft/owltype-macos/compare/1.5.12...1.5.13

<a name="1.5.12"></a>
## 1.5.12 (2026-07-28)

### 主要功能更新 | Major Updates
- 划词工具箱新增第 8 个技能「任务书」：选中一段口述的模糊需求，按目标七问（目的 / 完成态 / 证据 / 反作弊 / 边界 / 取舍 / 未知）整理成一份能独立交出去执行的任务书，预览确认后替换原文 (#64)
  - 缺的信息分两级处理：能合理推断的直接补上并标注「（推断）」，推断不出的落进〈未知〉一节等你裁决；只有「目的」和「完成态」双双缺失时才会反问你，不会为每个空档都来打断一次
- 候选窗的多行候选改为「翻页才展开」：组字一开始仍是熟悉的单行，只有你真的翻了页才展开上下文行——不翻页的短词输入不再被突然变高的窗口打断 (#63)
  - 翻页后上方固定保留一行前页候选，走到末页也不会掉回单行，回头找刚翻过去的那个字不用再翻回来
  - 后页行数上限从 2 提到 4、默认 4，设置里相应多了「跟 3 页 / 跟 4 页」两档；此前存的 1 行 / 2 行选择原样生效
  - 前后页那几行也显示编码提示注释，与主行同一个开关控制

**Full Changelog**: https://github.com/semantic-craft/owltype-macos/compare/1.5.11...1.5.12

<a name="1.5.11"></a>
## 1.5.11 (2026-07-27)

### 主要功能更新 | Major Updates
- 新手引导多一步「完整词库」，上一版那次「同意并下载」的问询也搬了进来：首次启动不再是先弹一个模态问你要不要下 90 MB，而是在引导里作为第二步当面讲清楚——版权缘由照旧，但你是在安装向导里做这个决定，不是被一个突然出现的窗口拦住 (#60)
  - 放在第二步是有讲究的：你同意后下载立刻在后台开始，随后「去系统设置启用法墨」和「选方案」这两步（尤其前者要跑一趟系统设置）正好把下载时间盖掉，走到最后一屏时多半已经下完
  - 也因为这个顺序，选方案那步的五笔/双拼不再会撞上「词库还没下」——那些方案的文件本来就在这个包里
  - 最后一屏在下载/编译没完成时会等你一下（按钮上直接显示进度），但留了「暂不等待，先开始使用」的出口；你要是选了「以后再说」，它绝不会拦你
  - 引导窗放大到 880×580，正文更宽、不再挤

### Bug 修復 | Bug Fixes
- 词库下载被打断后不再从头再来：此前中途退出或注销会丢掉已下的部分，重来一次又是完整的 90 MB。现在按文件续传，校验通过的部分直接复用 (#60)
- 下载进度条不再长时间不动：此前进度按「下完一个文件」跳一格，而最大的那个语法模型有 40 MB，下载期间进度条一动不动，看起来像卡死。现在按字节实时走，那个大文件也不再整块占着内存 (#60)
- GitHub 直连不通时自动换源：下载源改成有序的一串（你自己配的镜像 → GitHub 直连 → 两个公共加速源），某个文件在一处取不到就换下一处继续，不再直接报「下载失败」让你自己想办法。所有来源都要通过同一份哈希校验，取到的内容对不上就换下一家，不会装进你的目录 (#60)
- 词库编译完成的时机现在是真的：此前「正在编译词库…」一闪而过，实际编译还在后台跑，你并不知道什么时候能用。现在这个状态会持续到 librime 真的编译完 (#60)

**Full Changelog**: https://github.com/semantic-craft/owltype-macos/compare/1.5.10...1.5.11
<a name="1.5.10"></a>
## 1.5.10 (2026-07-27)

### 主要功能更新 | Major Updates
- 完整词库改为「你同意了才下」：法墨安装包只内置自建的清洁室精简词库，五笔、简体拼音、小鹤双拼等方案的词库来自第三方开源项目（雾凇拼音 rime-ice、极点五笔86）。此前这批词库（约 90 MB）由首启在后台静默拉取，你既不知道它在下载，失败了也只写进设置页状态——看不到，只会觉得候选质量差 (9f5f260)
  - 既然不随包分发本就是为了避免版权争议，代你下载同样不该由法墨替你决定：现在首启会弹窗说清缘由，你点「同意并下载」才开始拉，并直接跳到设置页看进度
  - 首启这次告知等到你没在打字时才弹（无合成 + 输入空闲），不会中途夺走焦点打断输入；选「稍后」会把焦点还给你原来的应用，之后随时可在「设置 → 键盘输入 → 完整词库」下载
  - 切到尚未下载的方案时会点名再问一次，不必自己去猜哪里能装
  - 设置页「完整词库」卡的说明也补上了这层缘由

### Bug 修復 | Bug Fixes
- 切到未随包分发的方案（如五笔）失败时，提示不再误导：此前会说「该方案可能尚未编译，请在设置里『应用配置改动』后重试」，可那些方案的文件压根不在磁盘上，照做也没用——现在改为说明版权缘由并直接给出下载入口；确实已下载却切换失败（真的未编译）时，原提示照常发出 (9f5f260)
- 已装应用冒烟检查 `check-installed.sh` 修复两处失效：断言仍停在单仓公开化之前，在任何按当前口径安装的机器上恒报 FAIL；且失败即退出，卡在第一条就把后面 6 条同类断言、TIS 层与候选级探针整段遮蔽——真回归无从发现。修复后跑满 23 条断言并汇总 (db8a3e8)

**Full Changelog**: https://github.com/semantic-craft/owltype-macos/compare/1.5.9...1.5.10

<a name="1.5.9"></a>
## 1.5.9 (2026-07-27)

### 主要功能更新 | Major Updates
- 「任意提问」的联网搜索改为「先检索、再作答」：由独立的搜索服务取回网页，再交给你当前默认的供应商作答。不再依赖模型自带的联网工具——配的是 DeepSeek 也能联网，「哪家模型能联网」这个概念就此消失 (f9b8f74)
  - 后端两家并存、Key 分开保存，切换不用重填：豆包搜索 Global 与 Perplexity Search
  - 一家不肯服务就顺位换下一家（4xx 换人）；断网、限流、服务端错误如实报错，不伪装成「换一家」。全部失败则退回普通问答；检索到 0 条按失败处理，不会注入空资料却署名联网
  - 答案下方的署名写的是真正答这一问的那家，而不是你配的那家
- 「任意提问」全链路强制关闭思考模式：此前只有划词技能和部分供应商的联网请求关了，普通问答与通义千问的联网请求都没关——实测答一句话先烧掉近千个思考 token、多等 5 秒 (f9b8f74)
- 供应商可以直接改模型，不必删了重加（Key 留空即保持不变）；密钥状态由两态改三态「已验证 / 已设置·未验证 / 未设置」——有值不等于能用，实机就踩到过 Key 已失效而设置页仍写「已设置」 (467ee3a)
- 设置页「技能平台」更名为「划词工具箱」，与功能本身同名；页内首卡改叫「启用与权限」。「快捷键设置 → 划词工具箱」补上一行说明：默认唤起键是双击 ⌥（Option），此处录的组合是并行入口，不录也不影响双击唤起 (0fb71a2)

### Bug 修復 | Bug Fixes
- Perplexity 检索结果里的裸控制字符会让整次提问失败（三次里出一次），已在解析前统一清洗；检索接地档位由 low 改 high——实测 low 档 5 条里只有 1 条带摘要，而三档时延完全一样 (e6b39b5)
- 豆包搜索每条结果的配图数上限填 0 等于没填（落回默认 3 张），改用真正生效的最小值 1 (6e4fdfd)

**Full Changelog**: https://github.com/semantic-craft/owltype-macos/compare/1.5.8...1.5.9

<a name="1.5.8"></a>
## 1.5.8 (2026-07-27)

### Bug 修復 | Bug Fixes
- 修复辅助功能授权后必须重启输入法才生效的问题：此前法墨启动时若尚未获得辅助功能授权，负责跨宿主快捷键的事件监听就不会安装，事后去系统设置授权也不会补上——设置页徽章已经翻绿，但录制的召唤/快发快捷键在 Chrome、VS Code 等宿主里依然没反应，直到注销或重启输入法 (77c033e)
  - 现在授权即刻生效：在系统设置里勾上开关的那一刻就补装完成，不必切回法墨；切回法墨窗口时也会再补一次，两路互为保险
  - 纯事件驱动，没有新增任何后台轮询——打字与划词链路的开销分毫未变
- 「唤起热键」设置行的「需辅助功能权限」提示不再滞留：授权后切回设置窗口即自动撤下 (77c033e)

**Full Changelog**: https://github.com/semantic-craft/owltype-macos/compare/1.5.7...1.5.8

<a name="1.5.7"></a>
## 1.5.7 (2026-07-26)

### 主要功能更新 | Major Updates
- 候选窗新增「卷轴」排列方向，取代原来的「折行」：一行就是一整页候选，第一行是当前页（带序号、可用数字键选），下方跟着后面一到两页（稍淡、无序号、可用鼠标点选），翻页时整块向上滚一行 (44b07b9)
  - 折行的问题是折来折去还是同一页：候选一个没多、白占高度，行数还随候选宽窄在一到三行之间跳，翻页圆点和展开箭头也跟着候选一起飘到方块里的随机位置
  - 数字键的含义分毫未变——序号只属于第一行。真正连续滚动的候选流需要重新映射数字键，会让「看到第 3 个」和「按 3 选中」对不上，因此没有采用
  - 设置里「排列方向」现在是 自动 / 横排 / 竖排 / 卷轴；选中卷轴后可选跟 1 页或 2 页
- 1.5.4 的「预览后页」开关退役，功能并入卷轴：原来的预览行不可点、纯淡显，现在成了卷轴的后页行，可以直接点选。此前开过这个开关的用户会自动落到卷轴，观感不丢；显式改选其他排列方向即以新选择为准 (44b07b9)

**Full Changelog**: https://github.com/semantic-craft/owltype-macos/compare/1.5.6...1.5.7

<a name="1.5.6"></a>
## 1.5.6 (2026-07-26)

### 主要功能更新 | Major Updates
- 划词工具箱重设计：不再一选中文字就自动弹出小菜单——选中后双击 ⌥（Option）键（或录制的召唤快捷键）呼出工具箱窗口，顶部是技能按钮行，下方就是「任意提问」输入框，对选中文本用技能加工或直接下指令 (331c371)
  - 三个旧入口退役：选中自动弹出、状态栏「任意提问」菜单项、直达热键；打字期间零 AX 调用，只在明确手势后读一次选区
  - 双击 ⌥ 判定为纯状态机：长按 ⌥、⌥+字母组合键、⌥+点击、双击 Shift 都不会误触发
- 技能列表精简为 7 项：删去公文排版、润色·多版本挑选、润色·仿我的范例——个性化加工需求由「任意提问」对选中文本直接下指令兜底；「结构化·加标签」并入「提示词优化」（补齐四要素并按语义加 XML 标签一次做完）；「任意提问」置顶技能列表并获得自己的开关（默认开），「润色·直接替换」简名「润色」 (331c371)
- 下架智谱 GLM：从供应商预设、联网搜索与来源核验中彻底移除 (c8a308d)

**Full Changelog**: https://github.com/semantic-craft/owltype-macos/compare/1.5.5...1.5.6

<a name="1.5.5"></a>
## 1.5.5 (2026-07-26)

### 主要功能更新 | Major Updates
- 候选窗选中态改为「通栏圆角」：撤掉顶光渐变、内侧白描边、外投影三层，只留纯色圆角块，并出血到面板内壁。此前四层叠出来的是「贴在玻璃上的一颗按钮」，翻页时整颗物件在飞 (66565f1)
  - 依据：面板本身已是玻璃层，选中态不该再是一个自带材质的物件，只该是面板内的一块 tint；圆角保留 8 而非直角出血，因为 macOS 选中态的惯例是圆角
  - 横竖排共用同一处理，排布切换不跳戏；行文字位置与面板宽度分毫未动

### Bug 修復 | Bug Fixes
- 候选窗与状态提示的窗口投影其实一直没画出来：窗口投影关着，而视图层那层模糊不撑布局、窗口尺寸又严格等于内容尺寸，等于没有落点。改由系统按内容形状绘制，并只在面板尺寸真的变化时重算，不占按键热路径 (66565f1)
- 清掉一个失效旋钮与两处与实现不符的注释：皮肤里的投影半径在上述改动后已零引用（看着能调、调了没反应） (66565f1)

**Full Changelog**: https://github.com/semantic-craft/owltype-macos/compare/1.5.4...1.5.5

<a name="1.5.4"></a>
## 1.5.4 (2026-07-26)

### Bug 修復 | Bug Fixes
- 快捷短语触发彻底修好：短语码回归裸码，参数对齐雾凇自带 custom_phrase（关前缀补全 + `initial_quality: 99`）——打全码短语置顶，打一半（如 `y`）零干扰 (2ef5973)
  - 1.5.2 的 `` ` `` 前缀方案证伪：`` ` `` 是雾凇拆字辅助码的引导键（search.lua），带前缀的码根本到不了短语 translator，短语等于整个失效
  - 新增启动期迁移：从 `famo_quick_send.json` 重放派生表与 patch，内容一致零写入——升级用户旧格式自动重写，不再依赖「碰巧重新保存」
- 部署提示 emoji off 标签 💀→👍，`ascii_mode`「Ａ」→「英」进公开种子 (2b345f0)

### 主要功能更新 | Major Updates
- 竖排候选窗重设计，横竖候选窗统一薄雾玻璃材质与顶光高亮 (0a2b247)
- 横排候选栏下方预览后两页候选 (b1e90f6)
- 「任意提问」改为划词技能兜底：对选中文本直接下指令、只回结果、一键复制并关窗 (1d74ee5)

**Full Changelog**: https://github.com/semantic-craft/owltype-macos/compare/1.5.3...1.5.4

<a name="1.5.3"></a>
## 1.5.3 (2026-07-26)

### 主要功能更新 | Major Updates
- 设置「维护与诊断」新增「重置用户词典…」：清空输入习惯与自造词学习记录，方案、皮肤、快捷短语等设置与词库均不受影响。确认弹窗默认按钮是取消；重置前把 `*.userdb` 整目录备份到 `.famo-backup/userdb-reset-<ts>/`，可手工还原 (fca5f6f, 40ce3f0)
  - 修的是 1.4.23 → 1.5.0 那三天种子为 Unihan 全汉字表时被学进 userdb 的繁体词频：升级到干净词库后 `fan ti zi` 首选仍是「繁體字」。属用户自己按的维护动作，不做静默自动净化 (closes #37)

**Full Changelog**: https://github.com/semantic-craft/owltype-macos/compare/1.5.2...1.5.3

<a name="1.5.2"></a>
## 1.5.2 (2026-07-25)

### Bug 修復 | Bug Fixes
- 快捷短语不再和正常打字抢候选：短语码统一带 `` ` `` 前缀，并关掉前缀补全、把 `initial_quality` 从 100 压到 1。此前码是裸字母且开着补全，打一个 `y` 就能命中码为 `yocc` 的短语，压在 有/用/言 前面 (39f9503, ac1f065)
  - 前缀只加在派生的 Rime 表这一层，`famo_quick_send.json` 仍存裸码 —— **存量短语自动获得前缀，不用重录**

### 主要功能更新 | Major Updates
- 设置「输入方式」卡片署名底座方案：拼音与双拼为雾凇拼音 rime-ice，五笔为极点五笔 86 (d496d19)

**Full Changelog**: https://github.com/semantic-craft/owltype-macos/compare/1.5.1...1.5.2

<a name="1.5.1"></a>
## 1.5.1 (2026-07-25)

### 主要功能更新 | Major Updates
- 公开包自带清洁授权词库 `famotype_base`（8,454 单字读音 + 336,042 词条，jieba + phrase-pinyin-data + Unihan kTGH，全部 MIT / Unicode-3.0），词条限定《通用规范汉字表》8105 字；同时把繁体字形的 rime-essay 移出发行包 (89cf6ff)
- 首次随 Release 提供首装 DMG（内含 FamoInstaller.app，免注销安装）

### 構建 | Build
- `archive` 补上 `package/sign_update` 依赖，修掉 `Error 127` (37e3d43)
- release ci 只构建到 `package`；archive 与 appcast 由本地 `scripts/release.sh` 负责 (4075dc4)
- 发布门的版本队列断言改用 1.4.17 下限，不再钉死字面量 (e3b5983)
- bump actions/checkout from 6.1.0 to 7.0.1 (0102415)

### 文檔 | Documentation
- README 补安装段落、界面截图与英文版 (b7b09d1, c6e5b66)

**Full Changelog**: https://github.com/semantic-craft/owltype-macos/compare/1.5.0...1.5.1

<a name="1.5.0"></a>
## 1.5.0 (2026-07-24)

### Bug 修復 | Bug Fixes
- honor the show-preedit toggle under inline_preedit (63bb2f6)
- stop derived v-variant rows snowballing into duplicates (40b4a74)
- deploy --build into Famo's own data root, not the process cwd (d6df59d)
- wubi date_translator 修正正则不锚行尾（上游行带尾随注释） (5c726c5)
- deliver Famo CLI notifications immediately so --reload survives DNC suspension (#21)
- 发布净化门只拦私人家目录路径，放行上游 CI（GitHub runner）公共构建前缀

### security
- harden public single-repo development (42ec4eb)
- add Swift CodeQL and dependency updates (#10) (b75d7e8)

### 主要功能更新 | Major Updates
- split 香槟橙 into 藏蓝 and new 燃橙 skins (ecaa1b4)
- 首启用户侧拉取完整词库（方案B） (58b9fa7)

### 文檔 | Documentation
- remove internal development docs from the public tree (66feae1)

### 構建 | Build
- run the release gate on Xcode 26 and seed before packaged builds (5e9f75c)
- declare the periphery scan target (d2d196e)
- pin all workflow actions to full commit SHAs (50e9d57)
- declare least-privilege permissions on product workflows (8cc1cb6)

**Full Changelog**: https://github.com/rime/squirrel/compare/1.4.23...1.5.0

<a name="famo-1.4.23"></a>
## 法墨 Famo 1.4.23 (2026-07-23)

### 更新与分发 | Updates
- 公开核心加入固定版本 Sparkle 2.6.2 更新客户端；更新只读取 `responsay.com/famo/appcast.xml`，不上传输入内容或用户数据。
- Sparkle 更新载荷固定到公开源码/发版仓的同版本 tag，并显式声明 package 安装类型。

<a name="famo-1.4.4"></a>
## 法墨 Famo 1.4.4 (2026-07-10)

### 更新与分发 | Updates
- 修复 Mac 自动更新与 Windows 发布共用 `famo-releases` 时，repository-wide `Latest` 被 Windows 版本占用后导致 Sparkle 更新包和 DMG 链接返回 404 的问题；Mac appcast 现在固定到当前版本 tag。
- 发布脚本改为写入真实 Responsay 官网仓，并在上传时拒绝复用含非 Mac 资产的 tag；发布后验证会跟随重定向并要求最终下载状态成功。

<a name="famo-1.4.2"></a>
## 法墨 Famo 1.4.2 (2026-07-08)

### 设置与输入 | Settings
- 修复「应用默认英文」对用户在设置里手动添加的 App 不生效的问题：现在手动添加的 App 首次聚焦即进入英文态（此前仅出厂预设生效，手动添加的项因未接上生效链而静默无效）。
- 方案切换更稳健：切换拼音方案失败时显式提示而非静默吞掉，并对首键做防退化处理，减少偶发落回旧方案。

### 安装与更新 | Install
- 安装器首屏补充隐私说明，接住系统「可访问键入内容」提示。

<a name="famo-1.4.1"></a>
## 法墨 Famo 1.4.1 (2026-07-07)

### 输入体验 | Input
- 修复在 Chromium 系浏览器（Chrome / Edge 等）地址栏用拼音打整句、宿主强制结束合成时，会落下原始拼音串、且退格易把整段删光的问题：改为落已转换的中文，无转换时回退原码，绝不丢已输入内容。（浏览器地址栏在合成串变短时会单方面终结输入合成，属 Chromium omnibox 与输入法协调的上游限制，此为输入法侧的非破坏性处理。）

<a name="famo-1.3.26"></a>
## 法墨 Famo 1.3.26 (2026-06-29)

### 安装与更新 | Install
- 修复 1.3.25 安装器在 Famo 已运行时可能没有真正执行 `--activate-once` 的问题；安装器现在直接运行短命激活命令，确保更新后写回系统输入源列表并刷新菜单栏。

<a name="famo-1.3.25"></a>
## 法墨 Famo 1.3.25 (2026-06-29)

### 安装与更新 | Install
- 独立安装器在刷新 TIS 输入源后，会启动已安装的 `Famo.app --activate-once` 触发现有输入源自修复，补上 macOS 未立即把法墨放进菜单栏输入源列表的场景。

### AI 与同步 | AI & Sync
- 增加画词菜单开关和选中文本 AI 操作入口，支持带上下文打开 AI 对话并按需自动提交。
- 完善供应商配置、联网搜索能力标识和用户词库/同步相关设置的保存与测试覆盖。

<a name="famo-1.3.24"></a>
## 法墨 Famo 1.3.24 (2026-06-29)

### 安装与更新 | Install
- 独立安装器改为已真机验证的事务更新：先校验内嵌 `Famo.app` 的签名、bundle id 和版本，再以 `.new/.old` 根目录 swap 更新 `/Library/Input Methods/Famo.app`，失败回滚，避免 nested 坏包。
- 更新/修复场景只刷新 TIS 输入源和菜单代理，不强制切换当前输入法；首次安装才尝试切到「法墨」。

<a name="famo-1.3.23"></a>
## 法墨 Famo 1.3.23 (2026-06-28)

### 安装与更新 | Install
- 自动更新改为只提示新版本并引导前往 `responsay.com/famo` 下载独立安装器，不再通过 Sparkle/pkg 自动安装。

<a name="famo-1.3.22"></a>
## 法墨 Famo 1.3.22 (2026-06-28)

### 安装与更新 | Install
- 安装/自动更新后强制刷新 macOS「Text Input」菜单栏状态项的显隐开关，修复系统偏好已开启但菜单栏仍不显示「法墨输入法」的问题。

<a name="famo-1.3.21"></a>
## 法墨 Famo 1.3.21 (2026-06-28)

### 安装与更新 | Install
- 自动更新安装后同时刷新 `TextInputMenuAgent`、`TextInputSwitcher` 和 `SystemUIServer`，让法墨更及时出现在菜单栏输入法列表中。

<a name="famo-1.3.20"></a>
## 法墨 Famo 1.3.20 (2026-06-28)

### 五笔 | Wubi
- 修复极点五笔86下 `z` 临时拼音反查的候选编码提示，打开「候选编码提示」后 `znihao` 可显示 `你好 wqvb`。

<a name="famo-1.3.19"></a>
## 法墨 Famo 1.3.19 (2026-06-28)

### 设置清理 | Settings
- 移除未生效的「符号自动替换」开关，避免用户以为 `16：00` 会被自动改成 `16:00`。
- 移除未生效的「多行自动编号」开关。
- 将空格设置文案收窄为「中文与英文间加入空格」，不再承诺中文与数字之间自动加空格。

### 五笔 | Wubi
- 修复五笔 `z` 临时拼音反查配置，纯五笔和五笔拼音混输下都能看到反查编码提示。

<a name="famo-1.1"></a>
## 法墨 Famo 1.1 (2026-06-20)

首个面向公众发行的法墨版本（此前 1.0 为内测 beta）。本条目随发行任务 G1–G7 增补；当前仅落地发行身份。

### 发行身份 | Release
- 设定法墨自有 marketing 版本为 1.1：应用 target 新增 `MARKETING_VERSION = 1.1`，`resources/Info.plist` 增补 `CFBundleShortVersionString = $(MARKETING_VERSION)`。
- 「关于法墨」现显示 `1.1 (<build>)`；构建号沿用 `CURRENT_PROJECT_VERSION`（继承上游 1.1.2）。

> 以下为继承自上游 Squirrel 的变更历史。

<a name="1.1.2"></a>
## 1.1.2 (2026-01-13)

### 構建 | Build
- use macos-latest image runner (550b355)
- upgrade action with node 24 (2cc3d17)

### 雜項 | Miscellaneous
- update Icon that can adapt with system color scheme (714325e)
- remove unused arg in bump_version (32db10d)

**Full Changelog**: https://github.com/rime/squirrel/compare/1.1.1...1.1.2

<a name="1.1.1"></a>
## 1.1.1 (2026-01-11)

### 構建 | Build
- build universal binary (2154997)

**Full Changelog**: https://github.com/rime/squirrel/compare/1.1.0...1.1.1

<a name="1.1.0"></a>
## 1.1.0 (2026-01-11)

### Bug 修復 | Bug Fixes
- boundary check to prevent crash (#1044) (1a70873)
- no index offset to an empty string (#1045) (ab1db6c)
- 開啓 `inline_candidate` 選項後移動光標導致崩潰 (#1047) (6137702)
- 橫向候選詞列表末尾元素高亮區域渲染錯誤 (#1071)

### 主要功能更新 | Major Updates
- 「系統原生」風格 `native` 跟隨系統主題切換明暗色調；提高文字對比度 (2fb92e8)
- `librime` 更新至 1.16.0：
  - 優化音節切分算法，調整簡拼、歧義切分路徑的權重
  - 修復糾錯候選排序權重以及與造句的策略衝突
  - 拼寫運算增設容錯規則 `derive/X/Y/correction`
  - 輸入方案自動引用組件默認配置 `default:/{navigator,selector}`

### 構建 | Build
- remove paths filter from release-ci for nightly builds (5232c45)
- fix sign_update call (d9a9155)

**Full Changelog**: https://github.com/rime/squirrel/compare/1.0.3...1.1.0

<a name="1.0.3"></a>
## 1.0.3 (2025-01-23)

#### 主要功能更新
* 新增翻䈎提示，以`style/show_paging: true/false`控制
* `librime` 更新至1.13.0：
  * 數字後標點優化，可用`punctuator/digit_separators`調整
  * `translator`可用多個`tag`
  * 詳見 librime [更新紀錄](https://github.com/rime/librime/blob/master/CHANGELOG.md)，含 1.12、1.13 兩個主要版本更新

#### 其它更新內容
* bug 修復
  * 自emoji面板切換後無法使用的問題
  * 每次開機重新布署的問題

#### Major Update
* Added paging indicator, gated by `style/show_paging: true/false`
* Update `librime` to 1.13.0:
  * Optimized punctuator after digits, customizable by `punctuator/digit_separators`
  * Allow `translator` to take multiple `tag`s
  * See librime [change log](https://github.com/rime/librime/blob/master/CHANGELOG.md) for details, including 1.12 and 1.13 major updates

#### Other Updates
* Bug fixes:
  * IME unavailable after using emoji-selection panel
  * Deploy upon every start-up regardless of changes

**Full Changelog**: https://github.com/rime/squirrel/compare/1.0.2...1.0.3

<a name="1.0.2"></a>
## 1.0.2 (2024-06-07)

#### 其它更新內容
* bug 修復
  * 未設定暗色主題時，配色不生效
  * 橫排時序號偏高
  * 帶 Alt 的快捷鍵不生效
  * App 特定設置 inline 不生效
  * `good_old_caps_lock` 關閉，且 Caps Lock 啓用時，Shift 無法輸入大寫字母
* Edge 瀏覧器默認行內編輯 (修 #906)
* 日誌置於 $TMPDIR/rime.squirrel 內，以便查找

#### Other Updates
* Bug fixes:
  * `color_scheme` doesn't apply in dark mode when `color_scheme_dark` is not set
  * Label baseline too high in horizontal orientation
  * Shortcut with Alt doesn't work
  * inline option in app specific setting doesn't work
  * when `good_old_caps_lock` turned to false, and Caps Lock is on, Shift cannot product upper case letter
* Edge defaults to inline mode (fix #906)
* Logs dir is now $TMPDIR/rime.squirrel for clarity

**Full Changelog**: https://github.com/rime/squirrel/compare/1.0.1...1.0.2

<a name="1.0.1"></a>
## 1.0.1 (2024-06-01)

#### 其它更新內容
* bug 修復
  * 不再注冊爲拉丁輸入法，修復 Caps Lock 切換輸入法時不能切換至西文的問題
  * 修復配色中的 candidate_list_layout, text_orientation 不生效問題
  * 修復字體名無法解析時，字號不生效問題
* 不再支持 `style/horizontal` 和 `style/vertical`

#### Other Updates
* Bug fixes:
  * Remove Latn repertoire so that switching IME by Caps Lock can toggle Squirrel and Latin input
  * Fix: candidate_list_layout, text_orientation do not take effect when put in color scheme
  * Fix: font point is ignored when font face is invalid
* Drop support for `style/horizontal` and `style/vertical`

**Full Changelog**: https://github.com/rime/squirrel/compare/1.0.0...1.0.1

<a name="1.0.0"></a>
## 1.0.0 (2024-05-30)

#### 主要功能更新
* 純 Swift 重寫，代碼更易維護，更易讀，貢獻代碼的門檻更低。今天就來看看源代碼，嘗試動手吧！

#### 其它更新內容
* UI 設置【**敬請留意**】
  * `style/candidate_format` 格式修改爲 `"[label]. [candidate] [comment]"`，原格式仍能使用，但建議遷移至更靈活、直觀的新格式
  * `style/horizontal` 將徹底移除，雖然本版程序仍支持，但會被新控件的默認值覆蓋
    請使用 `candidate_list_layout`: `stacked`/`linear` 和 `text_orientation`: `horizontal`/`vertical`
  * `style/label_hilited_color` 已移除，請使用 `style/hilited_candidate_label_color`
  * `native` 配色小幅修改，減小字號，更像原生輸入法
* UI 
  * 在菜單欄新增日志檔案夾，方便快速進入
  * 序號居中顯示，更像原生輸入法
* 新增 `--help` 命令行命令，以便查詢支持的命令
* bug 修復
  * 減少使用<kbd>⇧</kbd>輸入大寫時造成中英切換的可能性
* librime：使用 stdbool 後綴 API，以便與 Swift 更好橋接

#### Major Update
* Migrated code to pure Swift, which is easier to code, read and learn. Build your own Squirrel today!

#### Other Updates
* UI settings (**Breaking Changes**)
  * `style/candidate_format` now updated to `"[index]. [candidate] [comment]"`, while the old format still works, please consider migrating to this more readable and flexible format at your convenience
  * `style/horizontal` will be dropped, it's still supported but will be overwrite by the default values of new options.
    Please adopt `candidate_list_layout`: `stacked`/`linear` and `text_orientation`: `horizontal`/`vertical`
  * `style/label_hilited_color` is removed, please use `style/hilited_candidate_label_color` instead
  * `native` color scheme is updated with smaller font size, to better match macOS builtin IME
* UI
  * Added a menu item for logs folder with easy access
  * labels will vertically center if label font is smaller than candidate font, to better match macOS builtin IME
* Added `--help` command line argument
* Bug fixes:
  * Reduce the chance that ascii mode may unintentionally switch when pressing <kbd>⇧</kbd> to enter Cap case
* librime: Use stdbool flavored API, for better Swift interoperation

**Full Changelog**: https://github.com/rime/squirrel/compare/0.18...1.0.0

<a name="0.18"></a>
## 0.18 (2024-05-04)

#### 主要功能更新
* 現可設定非高亮候選項背景色：
  * 以 `preset_color_schemes/xxx/candidate_back_color: 0xAABBGGRR` 設定，未設定則不啓用本功能
  * 以 `style/surrounding_extra_expansion` 控制非高亮候選背景大小，正數則相對高亮背景擴大，負數則相對高亮背景收縮，默認爲0
* 更稳定的介面渲染，尤其繪文字無論橫排豎排皆能穩定顯示，行高不會跳變
* 支持鼠標操作：
  * 鼠標懸浮則更改高亮候選，點擊則選定候選，滾輪和觸控板滑動則翻䈎
  * 點擊編碼區則可前後移動光標位置
* 其它介面改進：
  * 解決候選框首次出現可能位於屏幕一角的問題
  * `style/border_height`、`style/border_width`、`style/line_spacing`、`style/spacing`現可正確處理負值
  * 字號可包含小數
  * 序號字號不同於候選字號時，序號居中
  * 可以`style/status_message_type`: `mix`(default) / `long` / `short`控制狀態改變時如何展示狀態標籤，默認短標籤優先，無短標籤則使用完整標籤，不再自動截取完整標籤首字，除非設爲`short`
  * 以`style/memorize_size`: `true`/`false`控制候選標是否在接觸屏幕邊緣時有粘性
  * `style/alpha`可爲0，爲0則完全隱藏候選框
  * 以`style/shadow_size`設定高亮候選背景的陰影，默認爲0，即無陰影
  * 以`style/mutual_exclusive`: `true`/`false`控制半透明顏色是否互相疊加，默認爲`false`，即互相疊加
* `librime` 更新至1.11.2：
  * 詳見 librime [更新紀錄](https://github.com/rime/librime/blob/master/CHANGELOG.md)，含 1.9、1.10、1.11 三個主要版本更新
* librime 插件現單獨構建，不再合併於 librime 內，本安裝包含 `lua`、`octagram`、`predict` 三個插件
* 最低支持的系統應爲 13.0，14.0 以上系統經過較好測試

#### 其它更新內容
* 啓用CI自動構建
* 應用 Clang 格式標準化
* 更新已過時的方法
* 支持沙盒機制

#### Main Updates
* Surrounding high lights for all candidates:
  * Set `preset_color_schemes/xxx/candidate_back_color` to enable (Not specified unless explicitly defined)
  * `style/surrounding_extra_expansion` controls the relative size to the selected candidate's surrounding block. Negative value means smaller, while positive means larger, default to 0.
* More reliable text layout, especially in vertical mode, and with exotic characters like Emoji.
* Mouse interactions:
  * Hover over to change selection, click on any candidate to select, and swipe or scroll to change page
  * Click in preedit area to change caret position
* Other UI improvements:
  * Resolve a issue that Squirrel panel shows in corner on first launch
  * `style/border_height`, `style/border_width`, `style/line_spacing` and `style/spacing` can now be negative.
  * All `font_size` accepts float number.
  * Labels are vertically centered when using a different `label_font_size` from the main `font_size`
  * Add `style/status_message_type`: `mix(default) / long / short` to Handle abbrev status label when status updates
  * Add `style/memorize_size: true/false` to control sticking panel width behavior 
  * `style/alpha: 0` is now valid, setting so completely hides the panel
  * Add `style/shadow_size` to specify shadow under selected candidate. Default to `0` with no shadow.
  * Add `style/mutual_exclusive`: `true`/`false` to allow colors not stacking on each other. Default to `false`
* `librime` updated to 1.11.2:
  * See librime [change log](https://github.com/rime/librime/blob/master/CHANGELOG.md) for details, including 1.9, 1.10 and 1.11 major updates
* librime plugins are built separately, no longer integrated inside librime library. This install package is compiled with `lua`, `octagram` and `predict` plugins
* Minimum OS supported should be 13.0, while 14.0+ is better tested

#### Other Updates
* Adopts CI workflow
* Applies Clang linting
* Modernized several deprecated methods
* Supports sandbox

#### 完整更新列表 Change Log
* build: specify build target OS in makefile by @LEOYoon-Tsaw in https://github.com/rime/squirrel/pull/727
* Consolidated update to Squirrel by @LEOYoon-Tsaw in https://github.com/rime/squirrel/pull/749
* Update INSTALL.md: Fix script by @EdgarDegas in https://github.com/rime/squirrel/pull/800
* fix action-changelog.sh by @hezhizhen in https://github.com/rime/squirrel/pull/794
* Update weasel introduction in README.md by @determ1ne in https://github.com/rime/squirrel/pull/777
* Upgrade GitHub action to v4 by @Bambooin in https://github.com/rime/squirrel/pull/834
* chore: use macos 14 runner with M1 by @Bambooin in https://github.com/rime/squirrel/pull/835
* Add mac app sandbox support. by @ShikiSuen in https://github.com/rime/squirrel/pull/841
* Apply clang format by @Bambooin in https://github.com/rime/squirrel/pull/836
* fix: fix wrong git blame ignore by @Bambooin in https://github.com/rime/squirrel/pull/845
* replace deprecated API calls by @groverlynn in https://github.com/rime/squirrel/pull/846
* fix(FamoPanel): text shown in top-left corner by @lotem in https://github.com/rime/squirrel/pull/856
* deps: update librime to 1.11.0 by @ksqsf in https://github.com/rime/squirrel/pull/860
* build(ci): nightly release by @ksqsf in https://github.com/rime/squirrel/pull/861
* ci: disable nightly build in forked repos by @Bambooin in https://github.com/rime/squirrel/pull/862

#### 新增貢獻者 New Contributors
* @EdgarDegas made their first contribution in https://github.com/rime/squirrel/pull/800
* @hezhizhen made their first contribution in https://github.com/rime/squirrel/pull/794
* @determ1ne made their first contribution in https://github.com/rime/squirrel/pull/777
* @ksqsf made their first contribution in https://github.com/rime/squirrel/pull/860

**Full Changelog**: https://github.com/rime/squirrel/compare/0.16.2...0.18

<a name="0.16.2"></a>
## 0.16.2 (2023-02-05)

#### 須知

 * 升級安裝後遇輸入法不可用，須手動重新添加 [#704](https://github.com/rime/squirrel/issues/704)

#### 主要更新

 * 更新 Rime 核心算法庫至 [1.8.5](https://github.com/rime/librime/releases/tag/1.8.5)
 * 修復：橫向候選欄 Tab 鍵應當用作移動插入點 [rime/librime#609](https://github.com/rime/librime/issues/609)
 * 修復：macOS Mojave 及以下版本單擊 Shift 等修飾鍵失效 [#715](https://github.com/rime/squirrel/issues/715)
 * 修復：全新安裝只添加一個輸入法選項（簡體中文） [#714](https://github.com/rime/squirrel/issues/714)


#### Bug Fixes

*   modifier change event in older macOS ([5c2b7e64](https://github.com/rime/squirrel/commit/5c2b7e64980b7e6b7eb3a8b392163ce89d244f37))
*   install one input mode or keep previous ones ([3bc6c2c0](https://github.com/rime/squirrel/commit/3bc6c2c0edbb1adaa22e79da65c6f0116b164de7))



<a name="0.16.1"></a>
## 0.16.1 (2023-01-30)


#### 主要更新

 * 更新 Rime 核心算法庫至 [1.8.4](https://github.com/rime/librime/releases/tag/1.8.4)
 * 修復：橫向候選欄不響應左方向鍵移動插入點



<a name="0.16.0"></a>
## 0.16.0 (2023-01-30)


#### 主要更新

 * 輸入狀態變化時顯示方案中設定的狀態名稱 [#540](https://github.com/rime/squirrel/pull/540)
 * 修正繪文字行高 [#559](https://github.com/rime/squirrel/issues/559)
 * 支持半透明視窗背景 [#589](https://github.com/rime/squirrel/pull/589)
 * 由 GitHub Actions執行自動構建 [#633](https://github.com/rime/squirrel/pull/633)
 * 將鼠鬚管的輸入語言註冊爲簡體中文及繁體中文 [#648](https://github.com/rime/squirrel/pull/648)
 * 可指定使用任意一種系統鍵盤佈局 [#687](https://github.com/rime/squirrel/pull/687)
   例如： `squirrel.yaml:/keyboard_layout: USExtended`
 * 區分左、右修飾鍵 [#688](https://github.com/rime/squirrel/pull/688)
 * 支持以命令行方式同步用戶數據 [#694](https://github.com/rime/squirrel/pull/694)
   命令： `Squirrel --sync`
 * 更新 Rime 核心算法庫至 [1.8.3](https://github.com/rime/librime/releases/tag/1.8.3)



<a name="0.15.2"></a>
## 0.15.2 (2021-02-13)


#### 主要更新

* 切換到其他輸入法或鍵盤時提交未轉換的輸入
* 修復工單 [#513](https://github.com/rime/squirrel/issues/513)
* 重製應用圖標，提升暗色背景下的可見度

#### Bug Fixes

* **FamoInputController:**  commit raw input when switching to other IME, closes #146 ([b875d194](https://github.com/rime/squirrel/commit/b875d194d9799ccc74453292c670fcca892799fa))
* **FamoPanel:**  use of uninitialized local variable linear, vertical ([e8b87a4f](https://github.com/rime/squirrel/commit/e8b87a4f97994001c6889ecc1d43fa38e7589e66))

#### Features

* **RimeIcon:**  updated app icon ([76d742b8](https://github.com/rime/squirrel/commit/76d742b8ee271c24dae5f98251a93930e57279ec))



<a name="0.15.1"></a>
## 0.15.1 (2021-02-11)


#### 主要更新

* 升級核心算法庫 [librime 1.7.3](https://github.com/rime/librime/blob/master/CHANGELOG.md#173-2021-02-11)
  * 修復若干內存安全問題
  * 修復並擊輸入法回車鍵上屏字符按鍵序列

* 指定候選註釋文字的字體、字號 `style/comment_font_face`, `style/comment_font_point`
* 修復無數字序號的候選樣式 `style/candidate_format`
* 優化界面代碼

#### Performance

* **FamoPanel:**  decompose candidate_format when loading theme ([803f6421](https://github.com/rime/squirrel/commit/803f64218384b505cbea1289af85a2b65f8f83f5), closes [#516](https://github.com/rime/squirrel/issues/516))

#### Bug Fixes

*   avoid implicit lossy integer transform ([da4fcbf2](https://github.com/rime/squirrel/commit/da4fcbf2b77ca8298eaa8043937ee2c98f95ee0f))
* **FamoPanel:**
  *  vertical glyph in comment text with smaller font ([c2e6f434](https://github.com/rime/squirrel/commit/c2e6f4347413a67278ab12eb388d5225e02e3fb1), closes [#522](https://github.com/rime/squirrel/issues/522))
  *  unspecified comment_font_point falls back to font_point ([8194d95a](https://github.com/rime/squirrel/commit/8194d95a82554c453f84ff4dd30eaa51affd10ae))
* **FamoPanel.m:**  error with candidate_format without the label part ([d2b839b6](https://github.com/rime/squirrel/commit/d2b839b6b5c415aa1cdd28e1ef7921949b90ee21), closes [#516](https://github.com/rime/squirrel/issues/516))

#### Features

* **FamoPanel:**  comment font config (#511) ([3d0ab6a2](https://github.com/rime/squirrel/commit/3d0ab6a209c31c0ac2b97bd8ab1bddcc269aa9bb))



<a name="0.15.0"></a>
## 0.15.0 (2021-02-06)


#### 主要更新

* 升級核心算法庫 [librime 1.7.1](https://github.com/rime/librime/blob/master/CHANGELOG.md#171-2021-02-06)
  * 遣詞造句性能提升40%
  * 支持拼音輸入法詞典擴展包
  * 升級中日韓統一表意文字和繪文字字符集數據
  * 並擊輸入支持Control、Shift等修飾鍵

* 發行通用二進制代碼，兼容搭載Intel處理器及Apple芯片的Mac電腦

* 界面新功能
  * 在原有界面樣式基礎上新增顯示直書文字的選項 `style/text_orientation`
  * 支持顯示輸入方案自定義的候選序號 `menu/alternative_select_labels`
  * 候選窗超長文字折行顯示
  * 編輯區高亮區塊支持圓角
  * 新增外觀配置項 `border_color`, `preedit_back_color`, `base_offset`（文字基線調整）
  * 支持P3色域
  * 「系統配色」自動適應深淺色外觀，或由用家自選用於深色模式的配色方案
  * 新增明暗兩款Solarized配色方案
    [`squirrel.yaml`](https://github.com/rime/squirrel/blob/master/data/squirrel.yaml)演示了P3色域、自選深淺系配色方案的用法

* 修復及規避若干軟件兼容問題

![有詩爲證](https://github.com/rime/home/raw/master/images/squirrel-vertical-text-light.png)
![有圖爲證](https://github.com/rime/home/raw/master/images/squirrel-vertical-text-dark.png)

#### Bug Fixes

* **FamoInputController:**  add back the Chrome address bar hack ([22ed91ea](https://github.com/rime/squirrel/commit/22ed91ea7d2c9807dedc8cd68709c82cdb3a5fd8), closes [#299](https://github.com/rime/squirrel/issues/299))
* **FamoPanel:**
  *  properties custom getter got wrong names ([d509c779](https://github.com/rime/squirrel/commit/d509c7791d288722a6782cca8c9afd7d0b440db5), closes [#494](https://github.com/rime/squirrel/issues/494))
  *  label format after candidate repeats label before, Closes #489 ([d2c34107](https://github.com/rime/squirrel/commit/d2c34107bdbec5767865582e4d217e546d576eca))
  *  native color scheme can only use semantic colors ([e6c69598](https://github.com/rime/squirrel/commit/e6c695983e610bd78d8c43b033a4c3602b632730))
  *  reimplement blendColors, tune background color fraction to increase contrast ([9b890f60](https://github.com/rime/squirrel/commit/9b890f60667c291216ff971b176534627f6a1cac))
* **FamoPanel.m:**  index out of bounds at drawSmoothLines() ([241b457f](https://github.com/rime/squirrel/commit/241b457fc0378c733ead8cb9352c156c12198cec))
* **build:**
  *  exclude architecture arm64 ([51f62cf7](https://github.com/rime/squirrel/commit/51f62cf7e52d779f8721f2ffcf5fc2b6720155c3))
  *  fix codesign error on Xcode11 ([11486644](https://github.com/rime/squirrel/commit/1148664423ae1fc986df184ef2f794790cd31834))
* **data/squirrel.yaml:**
  *  force inline in Chrome to work around bksp ([69112996](https://github.com/rime/squirrel/commit/69112996441fdae1d1778ac9a32eb98f6a8e7841))
  *  force inline mode in Telegram app ([34f2d382](https://github.com/rime/squirrel/commit/34f2d38216a7483ed8634da5de8409f6a3d7f542))
* **squirrel.yaml:**  unset default value for style/candidate_list_layout to fall back style/horizontal ([a9af3364](https://github.com/rime/squirrel/commit/a9af33644ff6c5ab0b7ea90a2af6715f1113fd68))

#### Features

* **FamoConfig:**  support display P3 color space ([8ff5f8d0](https://github.com/rime/squirrel/commit/8ff5f8d024c034f2217c67cf8dc77aa47a5a7b34))
* **FamoInputController:**
  *  app option `inline` forces inline mode ([699fee0f](https://github.com/rime/squirrel/commit/699fee0fd2c9808667fd60426f1abc8c09d7ff8d))
  *  support chording with Control, Alt or Shift keys ([118aee61](https://github.com/rime/squirrel/commit/118aee617089b4c7a3e448a42ea0b4c65eae5895))
* **FamoPanel:**
  *  optimize window size for big/small text ([150c5533](https://github.com/rime/squirrel/commit/150c5533f8862b242e1837fb0b62e97429cbb2a3))
  *  merge lyc/dark_mode, with slight modifications ([5a587fca](https://github.com/rime/squirrel/commit/5a587fca16d7b6c842682f285949041871ed80bf), closes [#449](https://github.com/rime/squirrel/issues/449))
* **app_options:**  support the `vim_mode` app option ([08ed4f45](https://github.com/rime/squirrel/commit/08ed4f4590e17c969f1536b347bbe1f05737d4aa), closes [#124](https://github.com/rime/squirrel/issues/124))
* **data/squirrel.yaml:**  solarized color schemes ([35b9ea76](https://github.com/rime/squirrel/commit/35b9ea76d2c3c4ce095bc838948ba43761022a12))
* **ui:**  vertical text orientation, rounded corner text with TextStorage, wrapping lone lines and border color ([c6c9302d](https://github.com/rime/squirrel/commit/c6c9302dcd537e0b72af729082390483bc3d07c0))



<a name="0.14.0"></a>
## 0.14.0 (2019-06-23)


#### 主要更新

* 升級核心算法庫 [librime 1.5.3](https://github.com/rime/librime/blob/master/CHANGELOG.md#153-2019-06-22)
  * 修復 `single_char_filter` 組件

* 建設安全、可靠、快速的全自動構建、發佈流程

* 安裝「八股文」語法數據庫（傳承字），可依照 [配方](https://github.com/lotem/rime-octagram-data) 在方案裏啓用

#### Features

* **package/add_data_files:**  update xcode project to install all files under data/plum ([2ab1810e](https://github.com/rime/squirrel/commit/2ab1810e94b963df27e6fd2e399465ccdabba138))
* **travis-ci:**  fetch latest rime binaries in install script, install extra recipes ([027679d5](https://github.com/rime/squirrel/commit/027679d58974845a83a393a313bbd63462a795b1))



<a name="0.13"></a>
## 0.13 (2019-06-17)


#### 主要更新

* 升級核心算法庫 [librime 1.5.2](https://github.com/rime/librime/blob/master/CHANGELOG.md#152-2019-06-17)
  * 修復用戶詞的權重，穩定造句質量、平衡翻譯器優先級 [librime#287](https://github.com/rime/librime/issues/287)

* 安裝預設輸入方案集，避免大多數方案依賴問題 [#279](https://github.com/rime/squirrel/issues/279)

#### Features

* **plum:**  bundle preset recipes ([7885c5fa](https://github.com/rime/squirrel/commit/7885c5fa6006e999c5a07ac1800e9afa15d629a8))



<a name="0.12.0"></a>
## 0.12.0 (2019-06-16)


#### 主要更新

* 升級核心算法庫 [librime 1.5.1](https://github.com/rime/librime/blob/master/CHANGELOG.md#151-2019-06-16)
  * 建設全自動構建、發佈流程
  * 更新第三方庫
  * 將Rime插件納入自動化構建流程。本次發行包含兩款插件：
    - [lbrime-lua](https://github.com/hchunhui/librime-lua)
    - [librime-octagram](https://github.com/lotem/librime-octagram)

#### Bug Fixes

* **squirrel.yaml:**  duplicate YAML key in color scheme dust ([44a4d7ee](https://github.com/rime/squirrel/commit/44a4d7ee3cad94c170616b7c8d9415a4f92c86d5))

#### Features

* **squirrel.yaml:**  udpate UI settings ([d8b1dc56](https://github.com/rime/squirrel/commit/d8b1dc569cc2c168f0fc5e8240ff6e049142fc24))
* **travis-ci:**  deploy release package ([c367b675](https://github.com/rime/squirrel/commit/c367b675bbca4f7e4467b71b9f42adbb888b77a5))



<a name="0.11.0"></a>
## 0.11.0 (2019-01-21)


#### 主要更新

* 安裝完成要求退出登錄，以保證註冊輸入法生效
* 修復升級、部署數據時發生的若干錯誤
* 關閉候選窗對摸蝦未系統深色模式的自動適配，以消除多餘的黑色邊框
* 新增 [拼寫糾錯](https://github.com/rime/librime/pull/228) 選項
  當前僅限 QWERTY 鍵盤佈局及使用 `script_translator` 的方案

#### Features

* **librime:**  update to librime 1.4.0 ([1f07c63c](https://github.com/rime/squirrel/commit/1f07c63c51f60ea5514819c0f3a05c33ee9aba5d))
* **pkg:**  logout after install ([c84001ea](https://github.com/rime/squirrel/commit/c84001ea4348b902543938d89d68306b1ea86b3f))
* **travis-ci:**  add Travis CI automated build ([8855101c](https://github.com/rime/squirrel/commit/8855101c0d90c118d4d1d58b757d11d76354bcda))

#### Bug Fixes

* **app:**  opt out of dark mode ([083817cb](https://github.com/rime/squirrel/commit/083817cba5ccb1f5b9589b7e7a2fbeca4ec4d9dd), closes [#273](https://github.com/rime/squirrel/issues/273))



<a name="0.10.0"></a>
## 0.10.0 (2019-01-01)


#### 主要更新

* 重新設計輸入法介面
* 新增介面配色方案：
  - 幽能／Psionics，作者：雨過之後、佛振，見於 [Rime 主頁](https://rime.im) 效果圖
  - 純粹的形式／Purity of Form
  - 純粹的本質／Purity of Essence
  - 冷漠／Apathy, 作者：LIANG Hai
  - 浮尘／Dust，作者：Superoutman
  - 沙漠夜／Mojave Dark，作者：xiehuc，使用新增的高亮區域圓角特性
  感謝所有 Rime 用家發揮創造力、參與輸入法的藝術加工。新的配色主題層出不窮。
  礙於能量有限，僅收錄了部分貢獻者的配色方案，以展示不同的設計思路和定製技巧。
  請大家利用各種平臺多多分享代碼。
* 改進對全屏遊戲的兼容性
* 修復了並擊輸入（chord-typing）的偶發錯誤
* 升級核心算法庫 [librime 1.3.2](https://github.com/rime/librime/blob/master/CHANGELOG.md#132-2018-11-12)
  * 支持 YAML 節點引用，方便模塊化配置
  * 改進部署流程，在 `build` 子目錄集中存放生成的數據文件
* 精簡安裝包預裝的輸入方案，更多方案可由 [東風破](https://github.com/rime/plum) 取得

#### Features

* **FamoPanel:**  add mojave_dark theme and hilited_corner_radius option ([51a1c8c8](https://github.com/rime/squirrel/commit/51a1c8c840cfc9093ad56777873c8a62abc4964f))
* **app icon:**  update app icon ([593ca16e](https://github.com/rime/squirrel/commit/593ca16ebc87852213348b55d1072d898af75ab6))
* **brise:**  new preset configuration; disable prebuilding binary data during install ([43f4eb0a](https://github.com/rime/squirrel/commit/43f4eb0a0f1551f385f517a24ba30ac364af2a8c))
* **chord:**  Tab, BackSpace, Return can be used as chording keys ([997f1539](https://github.com/rime/squirrel/commit/997f15396615de4a3f65e5595ce1f5edf75263a1))
* **data/squirrel.yaml:**  add two more color schemes ([48b5138c](https://github.com/rime/squirrel/commit/48b5138c53d30e433a5c4de95c7a366e51f94e2e))
* **install:**  preload minimal rime data, fetch packages in postinstall script ([d2b174c9](https://github.com/rime/squirrel/commit/d2b174c9bbb263f1cf0953ddb4a607e68525e396))
* **package:**  make package && make archive ([c350c086](https://github.com/rime/squirrel/commit/c350c086d7321157c955275bbc4cec02a7f9b9eb))
* **squirrel.yaml:**
  *  add color schemes `purity_of_essence`, `apathy`, `dust` ([246a5797](https://github.com/rime/squirrel/commit/246a5797c49bd941fff80523523935dcf3c9a14d))
  *  ascii mode by default in hyper.is ([bda9f48e](https://github.com/rime/squirrel/commit/bda9f48e9c49f2514b885e31cceca579204506c3))
* **submodules:**  switch to /plum/ ([56e62287](https://github.com/rime/squirrel/commit/56e62287004b3f4579c966ed654d92e1dfc51f5e))

#### Bug Fixes

* **FamoPanel:**
  *  highlight overlapping between adjacent candidates ([128c8f31](https://github.com/rime/squirrel/commit/128c8f310e70112282d445aa3716774850fc846c))
  *  fix rounding errors and highlight rounding corners correctly ([026c6980](https://github.com/rime/squirrel/commit/026c6980b5b5899c2f0b2be2c61d315cc49552c9), closes [#240](https://github.com/rime/squirrel/issues/240))
  *  display panel on top level in the proper way ([cee5c5d7](https://github.com/rime/squirrel/commit/cee5c5d70e523f4ab6c336dfd8941f7d7a7d3c35))
* **chord input:**  unfinished chord often caused by fast tap typing ([672af6c9](https://github.com/rime/squirrel/commit/672af6c972fcb99e532b171488ef0a4a3f06e985))
* **postinstall:**
  *  Revert "fix(postinstall): run rime-install preset packages" ([f0a2f45b](https://github.com/rime/squirrel/commit/f0a2f45bba81cafb5a67df09d4392750a38f0483), closes [#262](https://github.com/rime/squirrel/issues/262))
  *  run rime-install preset packages ([de8f32a2](https://github.com/rime/squirrel/commit/de8f32a2c00c4fac4cd0a23b80722e3129477086))
  *  run `Squirrel --install` as login user; do not update packages during installation ([66948afe](https://github.com/rime/squirrel/commit/66948afe6c50ef1a72a55abd505d2c8ceae4fe37))



<a name="0.9.26.2"></a>
## 鼠鬚管 0.9.26.2 (2014-12-23)

  * 修復：安裝後輸入法在一些 app 中無法啓用 [#43](https://github.com/lotem/squirrel/issues/43)

<a name="0.9.26.1"></a>
## 鼠鬚管 0.9.26.1 (2014-12-22)

  * 修復：0.9.26 版本設置 `translator/enable_user_dict: false` 發生崩潰

<a name="0.9.26"></a>
## 鼠鬚管 0.9.26 (2014-12-16)

#### 【鼠鬚管】變更集

  * 修復：在 Java 程序（如 IntelliJ IDEA）中不能輸入的問題
  * 修復：`app_options:` 在 OS X 10.10 Yosemite 下無效的問題

#### Rime 算法庫變更集

  * 變更：採用 LevelDB 格式的用戶詞典，舊的用戶詞典 `*.kct` 將在部署時升級
  * 優化：新的 `.bin` 固態詞典結構，可節省 20% ~ 50% 空間
  * 新增：中文／西文半角標點切換
  * 改進：摺疊方案選單中的狀態切換選項以顯示更多方案，按空格鍵或選 2 展開選項
  * 改進：向左右移動光標後，回退鍵（BackSpace）用於刪除編碼字符而非撤銷選詞
  * 修復：【地球拼音】兼作聲調的「,」鍵在其他情況下未識別爲逗號
  * 修復：`affix_segmentor` 選擇部分匹配的候選詞後應使標籤繼續有效
  * 修復：OpenCC 配置文件及詞典缺失時輸入法崩潰
  * 新增：`cjk_minifier` 可用作 filter 過濾拼音輸入法中的罕用字
  * 新增：`single_char_filter` 使字型輸入法中的候選單字優先於詞組
  * 新增：匹配編碼並自動上屏，配置項 `speller/auto_select_pattern:`

#### 【東風破】變更集

  * 新增：OpenCC 1.0 詞典及配置文件，提供繁→簡、簡→繁轉換及臺灣、香港用字標準
  * 新增：【拼音加加】雙拼方案，標識爲 `double_pinyin_pyjj`
  * 新增：【朙月拼音】【倉頡五代】用 `/a`、/1` 輸入特殊字符、數字
  * 修復：【注音】省略聲調時，音節切分歧義處理不當
  * 優化：【宮保拼音】自動清除無效的按鍵組合
  * 優化：`symbols.yaml` 調整常用字符的順序
  * 更新：【八股文】【朙月拼音】【地球拼音】【粵拼】【中古漢語拼音】

<a name="0.9.25"></a>
## 鼠鬚管 0.9.25 (2014-03-29)

#### Rime 算法庫變更集

  * 新增：中西文切換方式 `clear`，切換時清除未完成的輸入
  * 改進：長按 Shift（或 Control）鍵不觸發中西文切換
  * 改進：並擊輸入，若按回車鍵則上屏按鍵對應的字符
  * 改進：支持對用戶設定中的列表元素打補靪，例如 `switcher/@0/reset: 1`
  * 改進：缺少詞典源文件 `*.dict.yaml` 時利用固態詞典 `*.table.bin` 完成部署
  * 修復：自動組詞的詞典部署時未檢查【八股文】的變更，導致索引失效、候選字缺失
  * 修復：`comment_format` 會對候選註釋重複使用多次的BUG

#### 【東風破】變更集

  * 新增：快捷鍵 `Control+.` 切換中西文標點
  * 更新：【八股文】【朙月拼音】【地球拼音】【五筆畫】
  * 改進：【朙月拼音·語句流】`/0` ~ `/10` 輸入數字符號

<a name="0.9.24.2"></a>
## 鼠鬚管 0.9.24.2 (2013-12-25)

#### 【鼠鬚管】變更集

  * 修復：MySQL Workbench 崩潰

#### Rime 算法庫變更集

  * 更新：librime 升級到 1.1
  * 新增：固定方案選單排列順序的選項 `default.yaml`: `switcher/fix_schema_list_order: true`
  * 修復：正確匹配嵌套的“‘彎引號’”
  * 改進：碼表輸入法自動上屏及頂字上屏（[示例](https://gist.github.com/lotem/f879a020d56ef9b3b792)）<br/>
    若有 `speller/auto_select: true`，則選項 `speller/max_code_length:` 限定第N碼無重碼自動上屏
  * 優化：爲詞組自動編碼時，限制因多音字而產生的組合數目，避免窮舉消耗過量資源

#### 【東風破】變更集

  * 新增：【注音·臺灣正體】
  * 更新：【粵拼】匯入衆多粵語詞彙
  * 優化：調整部分異體字的字頻

<a name="0.9.23"></a>
## 鼠鬚管 0.9.23 (2013-12-01)

#### 【鼠鬚管】變更集

  * 新增：非嵌入式編碼行，`style/inline_preedit: false`
  * 變更：候選窗默認英文字體設爲 Lucida Grande，非嵌入模式中較爲美觀
  * 改進：高亮候選的背景色延伸到候選註釋區域，新增配色選項 `hilited_comment_text_color:`
  * 改進：提示（碼表輸入法）大字符集開關狀態「通用／增廣」
  * 修復：[Issue 509](https://code.google.com/p/rimeime/issues/detail?id=509) 打開方案選單時設定 `style/label_color` 被重置

#### Rime 算法庫變更集

  * 更新：librime 升級到 1.0
  * 修復：`table_translator` 按字符集過濾候選字，修正對 CJK-D 漢字的判斷

#### 【東風破】變更集

  * 優化：【粵拼】兼容[教育學院拼音方案](http://zh.wikipedia.org/wiki/%E6%95%99%E8%82%B2%E5%AD%B8%E9%99%A2%E6%8B%BC%E9%9F%B3%E6%96%B9%E6%A1%88)
  * 更新：`symbols.yaml` 由 Patricivs 重新整理符號表
  * 更新：Emoji 提供更加豐富的繪文字
  * 更新：【八股文】【朙月拼音】【地球拼音】【中古全拼】修正錯別字、註音錯誤

<a name="0.9.22"></a>
## 鼠鬚管 0.9.22 (2013-11-09)

#### 【鼠鬚管】變更集

  * 變更：不再支持 OS X 10.6，因切換到 libc++
  * 修復：安裝後重新登錄系統，鼠鬚管從輸入法列表中消失的BUG
  * 優化：更換狀態欄圖標，與系統自帶輸入法風格一致

#### Rime 算法庫變更集

  * 優化：同步用戶資料時自動備份自定義短語等 .txt 文件
  * 修復：【地球拼音】反查拼音失效的問題
  * 變更：編碼提示不再添加括弧（，）及逗號，可自行設定樣式

#### 輸入方案設計支持

  * 新增：`affix_segmentor` 分隔編碼的前綴、後綴
  * 改進：`translator` 支持匹配段落標籤
  * 改進：`simplifier` 支持多個實例，匹配段落標籤
  * 新增：`switches:` 輸入方案選項支持多選一
  * 新增：`reverse_lookup_filter` 爲候選字標註指定種類的輸入碼

#### 【東風破】變更集

  * 更新：【粵拼】補充大量單字的註音
  * 更新：【朙月拼音】【地球拼音】導入 Unihan 讀音資料
  * 改進：【地球拼音】【注音】啓用自定義短語
  * 修復：【朙月拼音·簡化字】通過快捷鍵 `Control+Shift+4` 簡繁切換
  * 改進：【倉頡五代】開啓繁簡轉換時，提示簡化字對應的傳統漢字
  * 變更：間隔號採用「·」`U+00B7`

<a name="0.9.21.1"></a>
## 鼠鬚管 0.9.21.1 (2013-10-09)

  * 修復：從上一個版本升級【倉頡】輸入方案不會自動更新的問題

<a name="0.9.21"></a>
## 鼠鬚管 0.9.21 (2013-10-06)

  * 新增：【倉頡】開啓自動造詞<br/>
    連續上屏的5字（依設定）以內的組合，或以連打方式上屏的短語，
    按構詞規則記憶爲新詞組；再次輸入該詞組的編碼時，顯示「☯」標記
  * 變更：【五筆】開啓自動造詞；從碼表中刪除與一級簡碼重碼的鍵名字
  * 變更：【地球拼音】當以簡拼輸入時，爲5字以內候選標註完整帶調拼音
  * 新增：【五筆畫】輸入方案（`stroke`），取代 `stroke_simp`
  * 新增：支持在輸入方案中設置介面樣式（`style:`）<br/>
    如字體、字號、橫排／直排等；配色方案除外
  * 改進：在 MacVim 中按 `^C` 或 `^[` 退出插入模式時自動切換輸入法
  * 改進：碼表輸入法連打，按 `Shift+BackSpace`、←鍵以字、詞爲單位回退
  * 修復：多次按「.」鍵翻頁後繼續輸入，不應視爲網址而在編碼中插入「.」
  * 修復：開啓候選字的字符集過濾，導致有時不出現連打候選詞的 BUG
  * 更新：修訂【八股文】詞典、【朙月拼音】【地球拼音】【粵拼】【吳語】
  * 更新：2013款 Rime 輸入法圖標

<a name="0.9.20.4"></a>
## 鼠鬚管 0.9.20.4 (2013-07-25)

  * 修復：原生配色方案候選序號顏色不正確

<a name="0.9.20.3"></a>
## 鼠鬚管 0.9.20.3 (2013-07-24)

  * 修復：0.9.20 版本引入【朙月拼音】詞典缺失詞組的BUG<br/>
    若其他詞典有相同問題，請刪除對應的 `.bin` 文件再重新部署
  * 修復：【地球拼音】「-」鍵輸入第一聲失效的BUG
  * 更新：`symbols.yaml` 增加一批特殊符號

<a name="0.9.20"></a>
## 鼠鬚管 0.9.20 (2013-07-24)

  * 新增：支持全角模式
  * 新增：【倉頡】按快趣取碼規則生成常用詞組
  * 更新：拼音、粵拼、中古漢語等輸入方案、繁簡轉換詞典
  * 修復：大陸與臺灣異讀的字「微」「檔」「蝸」「垃圾」等
  * 變更：設置 `show_notifications_when: never` 不再提示輸入法狀態
  * 修復：自定義中西文切換鍵 `Control+space` 無法切回中文模式
  * 修復：用戶詞典未能完整支持 `derive` 拼寫運算產生的歧義切分
  * 新增：（輸入方案設計用）干預多個 translator 之間的結果排序<br/>
    選項 `translator/initial_quality: 0`

<a name="0.9.19"></a>
## 鼠鬚管 0.9.19 (2013-06-24)

  * 新增：切換輸入法狀態時在光標處延時顯示當前狀態
  * 修復：無法同步／合併 Windows 系統下生成的用戶詞典快照
  * 改進：方案選單按選用輸入方案的時間排列
  * 新增：快捷鍵 Control+Shift+1 切換至下一個輸入方案
  * 新增：快捷鍵 Control+Shift+2~5 切換輸入模式
  * 改進：綜合候選詞的詞頻和詞條質量比較不同 translator 的結果
  * 修復：自定義短語不應參與組詞
  * 修復：「链」「坂」「喂」在簡化字模式下無法組詞（須清除用戶字頻）
  * 新增：對特定類型候選字不做繁簡轉換<br/>
    例如不轉換反查字 `simplifier/exclude_types: [ reverse_lookup ]`

<a name="0.9.18"></a>
## 鼠鬚管 0.9.18 (2013-04-26)

  * 新增：配色方案【曬經石】／Solarized Rock
  * 新增：Control+BackSpace 或 Shift+BackSpace 回退一個音節
  * 新增：固態詞典可引用多份碼表文件以實現分類詞庫
  * 新增：在輸入方案中加載翻譯器的多個具名實例
  * 新增：以選項 `translator/user_dict:` 指定用戶詞典的名稱
  * 新增：支持從用戶文件夾加載文本碼表作爲自定義短語詞典<br/>
    【朙月拼音】系列自動加載名爲 `custom_phrase.txt` 的碼表
  * 修復：繁簡轉換使無重碼自動上屏失效的 BUG
  * 修復：若非以 Caps Lock 鍵進入西文模式，
    按 Caps Lock 只切換大小寫，不返回中文模式
  * 變更：Alfred 2 初始進入西文模式
  * 變更：`r10n_translator` 更名爲 `script_translator`，舊名稱仍可使用
  * 變更：用戶詞典快照改爲文本格式
  * 改進：【八股文】導入《萌典》詞彙，並修正了不少錯詞
  * 改進：【倉頡五代】打單字時，以拉丁字母和倉頡字母並列顯示輸入碼
  * 改進：使自動生成的 YAML 文檔更合理地縮排、方便閱讀
  * 改進：碼表中 `# no comments` 行之後不再識別註釋，以支持 `#` 作文字內容
  * 改進：檢測到因斷電造成用戶詞典損壞時，自動在後臺線程恢復數據文件

<a name="0.9.17"></a>
## 鼠鬚管 0.9.17 (2013-01-31)

  * 改進：安裝完畢自動啓用鼠鬚管
  * 變更：Caps Lock 燈亮時默認輸出大寫字母 [Gist](https://gist.github.com/2981316)
  * 新增：支持設定候選行間距 `style/line_spacing:`
  * 新增：支持並擊輸入；並擊速度選項 `chord_duration:`<br/>
    並擊輸入方案【宮保拼音】
  * 新增：無重碼自動上屏 `speller/auto_select:`<br/>
    輸入方案【倉頡・快打模式】
  * 改進：允許以空格做輸入碼，或作爲符號頂字上屏<br/>
    `speller/use_space:`, `punctuator/use_space:`
  * 改進：【注音】輸入方案以空格輸入第一聲（陰平）
  * 新增：特殊符號表 `symbols.yaml` 用法見↙
  * 改進：【朙月拼音・簡化字】以 `/ts` 等形式輸入特殊符號
  * 改進：標點符號註明〔全角〕〔半角〕
  * 優化：同步用戶資料時更聰明地備份用戶自定義的 YAML 文件
  * 修復：避免創建、使用不完整的詞典文件
  * 修復：糾正用戶詞典中無法調頻的受損詞條

<a name="0.9.16"></a>
## 鼠鬚管 0.9.16 (2013-01-18)

  * 新增：支持設定候選序號的字體和顏色 `squirrel.yaml`
  * 改進：支持備用字體列表，以「`,`」分隔字體名稱
  * 改進：支持在配色方案中設定字體、窗口樣式等選項
  * 新增：預設配色方案「簡約白」by Chongyu Zhu
  * 新增：可選用 OS X 10.8 的通知中心顯示輸入法狀態通知
    感謝 Chongyu Zhu 爲鼠鬚管添加以上新功能。
  * 修復：手動升級後直到註銷登錄仍在使用舊版本的問題
  * 修復：0.9.15 版本安裝了錯誤的詞典文件</br>
    如果除【朙月拼音】外還有其他詞典用 0.9.15 版本編譯後出錯，
    請刪除用戶文件夾中對應的 `.bin` 文件，再用新版本部署。

<a name="0.9.15.1"></a>
## 鼠鬚管 0.9.15.1 (2013-01-17)

  * 新增：Caps Lock 點亮時，切換到西文模式，輸出小寫字母<br/>
    選項 `ascii_composer/switch_key/Caps_Lock:`
  * 新增：支持 Emacs 風格的編輯鍵 Control + 字母
  * 修復：一處內存泄漏
  * 修復：用戶詞典有可能因讀取時 I/O 錯誤導致部份詞序無法調整

<a name="0.9.14.5"></a>
## 鼠鬚管 0.9.14.5 (2013-01-10)

  * 新增：接收外部應用請求重新部署的通知，及命令行選項 Squirrel --reload
  * 修復：從 0.9.11 及更早的版本升級用戶詞典出錯</br>
    如果因此丟失詞彙，手動恢復的方法是：執行「同步用戶資料」

<a name="0.9.14"></a>
## 鼠鬚管 0.9.14 (2013-01-07)

  * 新增：同步用戶詞典，詳見 [Wiki » UserGuide](https://code.google.com/p/rimeime/wiki/UserGuide)
  * 新增：上屏錯誤的詞組後立即按回退鍵（BackSpace）撤銷組詞
  * 改進：拼音輸入法中，按左方向鍵以音節爲單位移動光標
  * 修復：【地球拼音】不能以 - 鍵輸入第一聲
  * 新增：設定候選字及序號格式的選項 `squirrel.yaml`: `style/candidate_format:`

<a name="0.9.13"></a>
## 鼠鬚管 0.9.13 (2012-12-26)

  * 優化：在編碼行分別標記已選定文字和未轉換的編碼
  * 修復：按左右鍵在編碼行移動插入焦點，光標位置更新不及時
  * 新增：切換狀態時是否顯示氣泡通知的選項 `show_notifications_when:`

<a name="0.9.12"></a>
## 鼠鬚管 0.9.12 (2012-12-23)

  * 新增：切換模式、輸入方案時彈出氣泡提示（安裝 Growl 效果最佳）
  * 新增：配色方案「Google」
  * 修復BUG：首次使用用戶目錄缺少 `squirrel.yaml`，部署之後才出現
  * 修復BUG：語句流輸入方案不記憶直接回車上屏的詞
  * 新增：分別以 `` ` ' `` 標誌編碼反查的開始結束，例如 `` `wbb'yuepinyin ``
  * 改進：形碼與拼音混打的設定下，降低簡拼候選的優先級，以降低對逐鍵提示的干擾
  * 優化：控制用戶詞典文件大小，提高大容量（詞條數>100,000）時的查詢速度
  * 刪除：因有用家向用戶詞典導入巨量詞條，故取消自動備份的功能，後續代之以用戶詞典同步

<a name="0.9.11"></a>
## 鼠鬚管 0.9.11 (2012-10-17)

  * 修復：選中的輸入方案、繁簡轉換等選項關機時不會保存的BUG
  * 變更：爲免除困惑，在代碼編輯器中恢復中文狀態（MacVim 除外）
  * 變更：部署快捷鍵由 Cmd+Option+R 改爲 Control+Option+`
  * 改進：部署時自動編譯輸入方案的自訂依賴項，如 emoji 表情
  * 改進：未曾翻頁時按減號鍵，不上屏候選字及符號「-」以免誤操作
  * 新增：開關碼表輸入法連打功能的設定項 `translator/enable_sentence`
  * 更新：《朙月拼音》《地球拼音》《粵拼》，修正多音字
  * 更新：《上海吳語》《上海新派》，修正註音
  * 新增：寒寒豆作《蘇州吳語》輸入方案，方案標識爲 `soutzoe`

<a name="0.9.10"></a>
## 鼠鬚管 0.9.10 (2012-09-19)

  * 修復：全新安裝無法建立用戶文件夾 `~/Library/Rime`
  * 修復：在 Quicksilver 中默認關閉漢字輸入的配置無效

<a name="0.9.9"></a>
## 鼠鬚管 0.9.9 (2012-09-17)

  * 新增：碼表輸入法啓用用戶詞典、字頻調整
  * 優化：自動編譯輸入方案依賴項，如五筆・拼音的反查詞典
  * 修改：日誌系統改用 glog，輸出到 `$TMPDIR/rime.squirrel.*`
  * 新增：針對特定程序禁用漢字輸入，如終端、代碼編輯器等
  * 優化：改進對 MacVim 命令模式的支持
  * 優化：適合 Retina 屏的輸入法圖標，感謝 leon.guan 幫忙！
  * 新增：【emoji表情】輸入方案，用法見 Wiki 《定製指南》
  * 更新：【明月拼音】【粵拼】【吳語】修正註音錯誤、缺字

<a name="0.9.8"></a>
## 鼠鬚管 0.9.8 (2012-07-08)

  * 新的 Rime logo
  * 新特性：碼表方案支持與反查碼混合輸入，無需切換或引導鍵
  * 新特性：碼表方案可在選單中使用字符集過濾開關
  * 新方案：【五筆86】衍生的【五筆・拼音】混合輸入
  * 新方案：《廣韻》音系的中古漢語全拼、三拼輸入法
  * 新方案：X-SAMPA 國際音標輸入法
  * 更新：【吳語】碼表，審定一些字詞的讀音，統一字形
  * 更新：【朙月拼音】碼表，修正多音字

<a name="0.9.7"></a>
## 鼠鬚管 0.9.7 (2012-06-10)

  * 提供指定候選窗邊界高度、寬度的選項 [Gist](https://gist.github.com/2290714)
  * 修復在 M$Office、BBEdit 等軟件中按Cmd鍵會清除選中文字的問題
  * 修復以 `rime_dict_manager` 導入文本碼表不生效的BUG（請升級該工具）；<br/>
    部署時檢查並修復已存在於用戶詞典中的無效條目
  * 檢測到用戶詞典文件損壞時重建詞典並從備份中恢復資料

<a name="0.9.6"></a>
## 鼠鬚管 0.9.6 (2012-06-0x)

  * 候選窗圓角效果、自定義色彩，感謝 waynezhang 貢獻代碼
  * 提供與【小狼毫】相當的一組配色方案
  * 新增「部署」熱鍵 Option+Command+R 、打開設定目錄的菜單項
  * 切換其他輸入法時，未完成的輸入立即上屏
  * 未經轉換的輸入如網址等不再顯示候選窗
  * 可於 `default.custom.yaml` 中設定全局的頁候選數
  * 可於導入【八股文】詞庫時限制詞語的長度、詞頻
  * 【倉頡】支持連續輸入多個字的編碼（不會記憶）
  * 【注音】改爲語句輸入風格，更接近臺灣用戶的習慣
  * 較少用的【筆順五碼】、【速記打字法】不再隨鼠鬚管發行
  * 修改BUG：簡拼 zhzh 因切分歧義使部分用戶詞失效

<a name="0.9.5"></a>
## 鼠鬚管 0.9.5 (2012-05-06)

  * 用 Shift+Del 刪除已記入用戶詞典的詞條，詳見 Issue 117
  * 可選用Shift或Control爲中西文切換鍵，詳見 Issue 133
  * 數字後的句號鍵識別爲小數點、分號鍵識別爲時分秒分隔符
  * 候選字的編碼提示以灰色顯示

<a name="0.9.4"></a>
## 鼠鬚管 0.9.4 (2012-04-15)

  * 探測失敗的啓動，預防設定不當導致持續崩潰、系統響應緩慢
  * 使用 `express_editor` 的輸入方案中，數字、符號鍵直接上屏
  * 輸入簡拼、模糊音時提示正音，【粵拼】【吳語】中默認開啓
  * 拼音反查支持預設的多音節詞、形碼反查可開啓編碼補全
  * 修復整句模式運用定長編碼頂字功能導致崩潰的問題
  * 修復碼表輸入法候選排序問題
  * 修復【朙月拼音】lo、yo 等音節的候選錯誤
  * 修復【地球拼音】聲調顯示不正確、部分字的註音缺失問題
  * 【五笔86】反查引導鍵改爲 z、反查詞典換用簡化字拼音
  * 更新【粵拼】詞典，調整常用粵字的排序、增補粵語常用詞
  * 新增輸入方案【筆順五碼】

<a name="0.9.3"></a>
## 鼠鬚管 0.9.3 (2012-04-04)

  * 支持非US鍵盤佈局
  * 支持多顯示器
  * 支持候選橫排
  * 支持自訂候選窗字體、字號、透明度
  * 通過語言欄菜單執行佈署操作
  * 通過Appcast檢查更新
  * 記憶繁簡轉換、全／半角符號開關狀態
  * 支持定長編碼頂字上屏
  * 延遲加載繁簡轉換、編碼反查詞典，降低資源佔用
  * 純單字構詞時不調頻
  * 新增輸入方案【速成】，速成、倉頡詞句連打
  * 新增【智能ABC雙拼】、【速記打字法】

<a name="0.9.2.1"></a>
## 鼠鬚管 0.9.2.1

  * 消除對第三方庫的依賴（用戶安裝失敗）
  * 新增安裝步驟：預編譯輸入方案，提升首次啓動速度

<a name="0.9.1"></a>
## 鼠鬚管 0.9.1

  * 新增備選輸入方案【注音】、【地球拼音】

<a name="0.9"></a>
## 鼠鬚管 0.9

  * 初試鋒芒
