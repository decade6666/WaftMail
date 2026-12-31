# Windows 原生签名编辑器 · 用户试用通过，整体验收仍受阻

## 收尾记录 · 2026-12-31

- 用户确认 Windows 试用没有问题，要求提交、合并、推送个人 fork、归档和清理。此处归档的是功能开发和用户试用记录，不表示全量测试、合并或发布成功。下文为各阶段当时的状态。
- 功能提交：52c6f62（富签名）、ee43f4c（候选版本）、b589911（正文 HTML、表格编辑及嵌套签名）。提交前后 diff --check 均为 0；版本、打包一致性和 56 份更新说明复核通过。未改变 CI、升级信任或发版方式。
- 保留未通过检查及原始命令见下文。合并前仍需核对当前分支 CI、全量测试及覆盖率。不得由旧版 CI 或手测推断已通过。

## 12-31 排版反馈 · ee43f4c 起，工作树仅任务文件未跟踪

- [x] CI 52918537239 已失败，非运行中。Windows 报告：mail_end_to_end_against_loopback_servers、group_suggestions_take_return_and_click。不得视为本次粘贴已通过。
- [x] Plan（请求 fable，暴露 Plan）与 agy（默认 CLI，SUCCESS、无拒绝、0）只读审查：建议共享 Windows HTML、保留签名布局、另设源码入口，正文先降级为分行文字。用户确认复制排版后的内容，文字仍在，选择保留表格外观而不是降级。正文实现可单独打开的整体排版块，非逐格直编。不放宽原有错误偏移测试。
- [x] A/B/C 实现已返回（请求 sonnet，暴露 trellis-implement，底层身份未核验）。A Windows `cargo test --locked -j 4 -p waftmail-rich-text` 65 通过，B 发送校验 RED 4/1，链接阻碍后定向 signature 14/14，C 独立 rustc 11/11。B 报告格式化 shim 意外自动安装 Rust 1.95.0，`rustup toolchain list` 见该版本和 active 1.100.1；未卸载、未改版本锁。
- [x] D 在 fix/rich-signatures / ee43f4c 脏树加入菜单和弹层、签名与正文源码粘贴、内存示例及合成测试。CF_HTML 歧义/col RED 11/2 → 13/13；菜单初次 E0425/E0599 → 单测 1/1。整合 RED 缺导入接口、弹层尚未挂接 E0609；接好后 Windows `cargo test --locked -j 3 -p waftmail-native --bin waftmail-native -- signature windows_html_paste` 88/1，未指定列宽时 [160,160]；短标签列测算后加 formatted_block 91/91，0。新草稿构造不经过用户撤销栈，同一时刻替换仍可分别撤销，RED E0599 → rich-text 66/66，0。
- [x] agy 默认 CLI 两次零工具只读（均 0、SUCCESS、无拒绝、未暴露底层模型）：① 确认新测试准备固定时钟隔离与中文 UTF-8 字节光标强化，不改原场景和预期；② 确认新入口应拒绝无内容粘贴和无效头，安全解析表格根，不单独改未点名的旧辅助函数。主会话采纳；`clipboard.rs` 新入口直接走 parse_body_raw + 表格根规范化，未启用块导入的旧 read_html 仍有 `<div>中文</div>` 字节切分问题，另行延期。保留原有无效头退纯文本语义。空脚本、重复偏移、UTF-8 前缀测试首跑分别失败，前两项 15/15，0，中文及完整套件待复验。
- [x] Windows `cargo +1.100.1 test --locked --manifest-path src-tauri/Cargo.toml --target-dir src-tauri/target -j 2` 406 通过、29 失败、15 忽略，101（WebDAV、分类、代理、邮件服务等，签名相关 14 通过）。WSL pnpm test:i18n 9/9、test:unit 118/118、typecheck、build 0（大包警告），test:browser 0 但 41 跳过。发布说明 56、版本、打包一致性检查 0，升级记录仍 0/5，退出 1。
- [x] Windows x64 同一工作树 ee43f4c + 32 个跟踪文件改动、6 个新增产品文件和任务记录；`CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0`。`cargo test --locked --no-fail-fast -j 4 -p waftmail-rich-text` 30+13+19+5+2+2=71 通过，含前导中文/emoji/注释、meta、残缺行和单元格两条入口；`cargo test --locked -j 4 -p waftmail-native --bin waftmail-native -- signature formatted_block windows_html_paste` 93 通过（457 过滤），`cargo build --locked -j 4 -p waftmail-native` 都退出 0，有既有警告。签名、正文合成 Windows CF_HTML → 保留四表及末行 → 请求组装和重开；验证净化、撤销重做、选区、快捷菜单、拒绝输入。主会话安全复核：只接受宿主净化后单表，拒绝伪造块上下文，按数值边界校验剪贴板，发送校验仅接收白名单、未新增远端图片或路径读取。
- [x] Windows 新试用副本 `src-tauri/target/signature-0.5.12-layout/waftmail-native.exe` 在已有 Cargo 缓存下，cmp 0，SHA256 `14185882a2970f25655df3ce633722cfe62b519b4f3d7aab5885141123e2c3e1`。直接启动内存示例 `--demo settings-html-table` 和 `--demo compose:html-table` 进程有响应窗口，退出检查 0，仅停止自启 PID。Windows RemoteSigned 拦下未签名的 `.local/preview/layout-windows.ps1`（1，未绕过）；无本轮截图、双击点击、真实系统粘贴、IME、真实投递或安装证据。新临时脚本、试用副本及同目录 app-tests.exe 保留未跟踪，不覆盖旧副本。
- [ ] Windows 全量 `cargo test --locked -j 3 --no-fail-fast -p waftmail-native --bin waftmail-native -p waftmail-core --lib -- --test-threads=3` 101。应用 547/550，失败 3 个开发目录/自启动，原 native/target 无 CACHEDIR.TAG。相同完整应用测试二进制 cmp 0，位于已有 Cargo 缓存根 `src-tauri/target` 的副本 --test-threads=3 复测 548/550，三项通过但两项单实例转交失败（101），没有手工制造标志或改断言。核心库 505 通过、34 失败、13 忽略（12 翻译、10 账户同步、9 shim 等）。新增出站顺序测试后共享后端同命令复测 405 通过、31 失败、15 忽略（101），签名 15/15 含出站顺序通过。不能排除其余回归。未测 80% 或基线，未提交、未推送、未合并、未发布。

- [ ] `cargo test --locked -j 3 -p waftmail-core --test mail_e2e` 101，单项 0/1；同二进制脱敏复测 101，`tests/mail_e2e.rs:96` Core::open 隔离数据库报 database is locked，尚未尝试投递。`cargo test --locked -j 3 -p waftmail-native --test compose_e2e` 指向新开发副本及合成 IMAP/SMTP，101，0/1，`compose_e2e.rs:325`。第一次过滤未保留错误细节；相同测试二进制脱敏复测 101，显示「无法启动邮件数据库 / 查找本地邮件数据 / 函数不正确」，之后等待应用响应超时（241.36s）。未到首个 draft-saved 检查点。旧测试日志已不在当前临时目录，无法逐项证明同源。
- [x] agy 默认 CLI（0、SUCCESS、无拒绝，身份未暴露）只读阻碍评估：全量失败、无覆盖率、旧 CI 和升级证据不可放行，保持隔离试用及记录未验证内容；主会话决定暂不发布、暂不动无关数据库和单实例实现。后续需在隔离的 Windows 本地文件系统验证锁、单实例和端到端；另需确认跨平台 CI、版本升级及 fork 首发策略。

## 0.5.12 候选 · 2026-12-31

- 用户后续要求合入 main、提交推送、正式发版，供 Windows 测试。仅面向个人 fork，未授权改发布流程、信任链或伪造验收。隔离树 `fix/rich-signatures`：代码 `52c6f62`，版本和双语说明 `ee43f4c`，47 个文件；仅任务目录未跟踪。主树与远端 main 仍为 `22411b9`，远端无同名任务分支。`git diff --check main...HEAD` 0。
- 用户另行授权向 fork 推送 `fix/rich-signatures` 并运行分支 CI。`git push origin HEAD:refs/heads/fix/rich-signatures` 与 `gh workflow run ci.yml --ref fix/rich-signatures` 退出 0；远端两个提交核对一致，运行 52918537239 为 workflow_dispatch / ee43f4c，已看到各平台启动，待 verify。未推 main、创建标签或发布。
- 启动分支 CI 前已核实 fork 无历史 Releases、标签或 Actions 运行。版本和发布说明：`bash native/scripts/ci/check-version.sh`、`python3 -B .github/scripts/check-desktop-packaging.py v0.5.12`、`python3 -B .github/scripts/release_notes.py --check-all docs/releases` 退出 0。`python3 -B native/scripts/ci/check-upgrade-acceptance.py` 在原版通过、候选退出 1：Mac 双架构、Windows、DEB、AppImage 五条记录全部只到 0.5.11。没有前一稳定版可供 `.github/scripts/prepare-desktop-release.py` 验签，更新地址仍为上游；未写验收表、改地址或触发正式发布。
- agy 默认 CLI（未暴露模型，0、SUCCESS、无拒绝）只读评估：本地提交、内存示例测试可继续，合并及正式发布受阻；主会话接受范围，纠正其记录数误读：0.5.12 是 0/5，不是 1/5。需合并前分支 CI、合并后 main push CI，及独立解决 fork 首发、升级验证和更新信任问题。
- WSL `pnpm build`、`pnpm typecheck`、`pnpm test:unit` 118/118、`pnpm test:i18n` 9/9 退出 0。`pnpm test:browser` 0 但仍 41 项跳过。Windows `cargo build --locked -j 3 -p waftmail-native` 0，有警告。`src-tauri/target/signature-0.5.12/waftmail-native.exe` 与构建产物 cmp 一致，原位置用 `--demo settings-compose` 启动成功，已检查 `.local/preview/interaction-838c3de9/placeholder.png`。本机开发示例，不是安装包。
- Windows `cargo test --locked -j 3 -p waftmail-native --bin waftmail-native -- --test-threads=3` 退出 101：528/533 通过，含 76 项签名及版本一致性；3 项开发版身份/自启动和 2 项单实例转交断言失败。
- Windows `cargo +1.100.1 test --locked --manifest-path src-tauri/Cargo.toml --target-dir src-tauri/target -j 2` 退出 101：394 通过、39 失败、15 忽略；11 个新增签名专项均通过。失败含 WebDAV、AI、代理、Gmail、Graph 回复收件人检查与内嵌图片读取，不能排除回归。未测 80% 覆盖率，未进行安装升级、真实邮件收发或正式签名。

- [x] 初始 main 22411b9 干净，隔离分支 fix/rich-signatures。用户确认 Windows、Logo、完整常用格式；以第二张截图为操作顺序参考，不复制皮肤。
- [x] 首轮只读 Plan（请求 fable，暴露 Plan，未核验模型）否决旧 React 入口。核对 docs/releasing.md:5、README、原生源码后撤回旧方案，不改 React 控件和网页测试。agy 默认 CLI（未暴露模型，退出 0，SUCCESS，无拒绝）建议共用编辑器、显式区分格式、避免猜测 HTML，表格重要、图片受隐私限制。主会话依据手机端纯文本使用方式改为单独本地格式，依据原生编辑器能力采用可编辑单元格与独立写信预览。
- [x] 修订版只读 Plan（请求 fable，暴露 Plan）方向可行；已补充独立剪贴板、分阶段契约、快捷插入、重写、Graph、图片及窗口边界。
- [x] 用户要求 agy 审查后派发 sonnet，并授权 Windows Rust。agy 默认 CLI 审查（退出 0，SUCCESS，无拒绝，实际模型未暴露）要求先锁契约、明确草稿移除状态、图片来源与限制。已落实至 design.md，主会话采纳；不改依赖声明。Windows Rust 1.100.1 / rustfmt / clippy 已安装且 metadata 通过，task 已 start。
- [x] A / B1 交付接口（请求 sonnet，工具暴露 trellis-implement，具体模型未核验）。Windows 定向 `cargo test --locked -j 4 -p waftmail-core --lib signature` 15/15，`cargo test --locked -j 4 -p waftmail-native --bin waftmail-native signature` 19/19，均由实现者报告退出 0；开发期间遇到 LNK1104、B1 RED 17 项和 A 新夹具与图片偏移问题，定向复测通过。尚非完整验收。
- [x] 主会话整合 A：三个新策略测试 RED（3 failed, exit 101），发送样式/标签/嵌套改为严格校验，Graph 兼容回退仅供 test，`cargo test --locked -j 4 -p waftmail-core --lib signature` GREEN（18 passed, 531 filtered, exit 0）。
- [x] B2 新 sonnet（工具暴露 trellis-implement）接手 B1 已退出范围。定向 Windows `cargo test --locked -p waftmail-native --bin waftmail-native signature` 46/46，剪贴板用合成数据。C/D 已按原计划并行派发 sonnet，只改各自文件。
- [x] C 两个设置入口、D 写信与草稿均已返回（请求 sonnet，暴露 trellis-implement，模型未核验）。agy 默认 CLI 只读复核既有 prefs_e2e 的真实控件适配、加强的 HTML 断言及写信测试初始化字段，均 PASS（退出 0、SUCCESS、无拒绝）。主会话对照差异，保留原场景、时间与断言。
- [x] 整合：粘贴边界 RED（多行次序、整段表格前缀、连续粘贴超限，16 passed, 3 failed, exit 101），空单元格及短文字后的图片命中先复现再修复，签名编辑相关 51/51 GREEN。补底色绘制、Tab 顺序、错误提示、保存后刷新写信缓存、不影响已开草稿以及无签名账号切换，应用 72 个签名专项通过。检查 HTML、剪贴板、图片来源、草稿和发送边界，未读取真实剪贴板或发信。
- [x] Windows SHA256 校验通过，Rust 1.100.1 编译、链接、运行空程序通过。pnpm install --frozen-lockfile、test:i18n 9/9、test:unit 118/118、build 基线退出 0。test:browser 退出 0，41 项均跳过（无 Chromium/WebKit），不作为原生验收。
- [x] Windows 原生编辑器基线串行复跑 14/14、未跳过、退出 0（vendor/taffy 既有 unused Result 警告）。此前 `cargo test --locked -j 4 -p waftmail-rich-text --lib --quiet` 退出 101（WSL 共享路径 quote 元数据写入 os error 5）；同一路径后续生成非空文件与指纹。agy 默认 CLI（exit 0，SUCCESS，无拒绝，未暴露模型）判断不阻塞写源码，建议串行测试及 Windows 本地输出。主会话选择现有路径先串行核验，未改变全局设置。

## 审查后的执行约束

- B 由一位实现者分 B1 模型/导入导出、B2 Windows 剪贴板与编辑视图两个阶段，主会话先查验 B1 接口再进入 B2。系统读取只在应用 signature/ 模块注入，不改正文默认粘贴；测试通用正文解析与粘贴不变。
- A 保存对应文字快照并校验，数据库级失效仅在文字实际改变时发生，覆盖 iCloud 和 WebDAV。Graph 新信和回复分测，内嵌图片纳入大小校验。单张上限 1 MiB、400 万像素，最多 8 张、总计 2 MiB；签名有效 HTML（含编码）最多 4 MiB，嵌套上限 32 层，越限提示并保留原编辑内容。缺图显示占位、可手动补图。
- C 编辑区默认 200px、最小 96px、上限随窗口，调高仅在本次打开期间保留。D 增列 `native/apps/waftmail/src/compose/window/slash.rs`：快捷命令只恢复或显示一份富签名；切换发件账号更新自动签名，主动移除的保持移除。AI 重写和版本切换不向正文拼接富签名。
- 目标 Windows 已按用户授权安装项目指定工具链，验证使用 1.100.1 MSVC、`CARGO_PROFILE_DEV_DEBUG=0` 和 `CARGO_INCREMENTAL=0`，仅命令内设置 PATH。保持单一 target 串行编译；未改依赖、全局设置、构建与发布流程。

## 待核验的环境问题

- `cargo test --locked -p waftmail-core --lib`（Windows，3 测试线程）退出 101：500 通过、36 失败、13 ignored。单跑翻译初始化在 UNC 新目录报 SQLite database is locked；OAuth 回环空响应，Graph 请求错误，Gmail 0/30，分类 4/5。原有失败测试、登录/分类/翻译代码未改，改动触及共享数据库结构；未做同机原版本对照，不能断定原因为环境。agy 默认 CLI（exit 0，SUCCESS，未暴露模型）建议归类、对照基线，判断可继续开发但阻塞验收，主会话采纳。未改系统代理与测试标准。
- 共享后端 `cargo +1.100.1 test --locked --manifest-path src-tauri/Cargo.toml -j 3` 首次 101：LNK1104，.o 长 267 字符。cmd 临时盘符解决编译，首次 373/60/15（通过/失败/忽略），退出 101。原版 `22411b9` 提取至隔离树 .local/base，同机对照原版 394/28/15，任务分支 402/31/15，均退出 101。23 共同失败、5 原版独有、8 分支独有。8 项串行复核各 7/8，均退出 101：原版失败 WebDAV 读取，分支失败 decision_tests::the_connection_test_says_whether_the_service_answers (request failed)。失败名单有波动，不证明全是环境问题。共享 target 下次必须按当前分支重新编译。原生库 36 项失败中 12 项明确 SQLite 锁，其他为模拟服务、同步和断言。

## 分工及排期（仅限以下资源；新文件为签名专用）

1. A 与 B 并行。A 数据及发信：`src-tauri/src/db/{schema,account_sync,mod,signature_tests}.rs`、`native/crates/waftmail-core/src/settings.rs` 和新增 core 设置测试、`src-tauri/src/mail/{mod,signature,smtp,graph}.rs`、`src-tauri/src/reliability_tests.rs`（仅新增用例）。保持共享 Account 和原纯文本接口，增加 core 读写本机格式的兼容入口；按账号独立表、删除级联，文字变化失效，格式与文字同事务、同冲突检查。把自包含签名中的图片在发送边界转换成内嵌图片：MIME 走 related + cid，Graph JSON 用 inline + contentId；不影响普通附件或其他正文。测试旧库重开、只改样式、并发、清空、同步替换、删除和实际生成的两种邮件载荷。
2. B 原生格式模型、剪贴板及可复用编辑内核：`native/apps/waftmail/src/{main.rs,signature.rs,signature/}`、`native/crates/rich-text/src/` 中仅选区样式、布局、解析与序列化相关模块及新增签名用例，`native/apps/waftmail/Cargo.toml`、`native/Cargo.lock`（只在获批后启用已有 windows 依赖的剪贴板和内存特性、按需启用已有 image 的 png/jpeg，禁止其他依赖变更）。Windows 读取 CF_HTML 字节片段，校验多字节边界及普通文本回退。复用现有编辑内核；签名专用块承载段落、表格单元格、图片，按选区提供格式命令，非签名正文不变。提供净化导入、可编辑模型、只读预览和导出；覆盖格式往返、危险输入、中文输入与选区撤销。
3. 主会话核对 A/B 接口后 C、D 并行。C 设置：`native/apps/waftmail/src/app/settings/{mod,view,accounts,field,prefs_e2e,signature}.rs` 及 `app/settings/signature/`，`src/i18n/messages/`（仅增签名词条）。两个入口共用控件；截图工具栏、键盘和菜单粘贴、名片使用用户确认的显示名与邮箱、手动选择补图、保存、滚动、调高，测量与绘制一致。保留已有纯文本 Field 测试场景和断言，新增原生窗口验收。
4. D 写信：`native/apps/waftmail/src/app/composing.rs`、`native/apps/waftmail/src/compose/{mod,reply,window,window/ai,window/saving,window/sending,tests}.rs` 及新签名测试。复用引用区分离思路，富签名在正文后引用前独立预览、可移除。新信/回复、草稿恢复与重写两处统一，正文编辑器和 AI 不接收签名块。不因账号切换串签名或恢复已移除的签名。原纯文本路径保留。

## 接口与验收

- `signature` 仍然是可读纯文本；本机补充可选的已净化 HTML，含受限 PNG/JPEG 数据。仅显式生成的签名块可被提取，不能把旧文字识别为 HTML。草稿使用自包含的版本标识块，恢复不重新插入；发送前移除内部标记，按需生成唯一内嵌引用。先约定 A/B 共享的标记、测试样例、图片上限和接口；不修改共享 ComposeRequest 结构。
- 限制 HTML 大小、嵌套和图片数量/字节/解码像素；图片只接受用户给出的字节或选择文件，不读取粘贴路径、远程 URL 或未知 cid。链接只允许 http/https/mailto/tel，禁脚本、危险样式与资源引用。读取数据库、草稿和发送转换时同样校验。禁止把原始内容写入日志。
## 整合验收 · 2026-12-31

- 工作区 `.local/worktrees/rich-signatures`，`fix/rich-signatures` / `22411b9`，未暂存 24 个修改、16 个新增源码文件和 4 个 Trellis 文件；主树干净。`git diff --check` 及新增文件尾空格检查退出 0。已审查真实差异和新增文件；编辑内核、GPUI 视图及设置控制文件超过 800 行，分别承担编辑、布局输入和设置命令，不跨边界扩展架构。
- WSL 前端改后 `pnpm typecheck`、`pnpm test:i18n`（9/9）、`pnpm test:unit`（118/118）、`pnpm build` 返回 0，`pnpm test:browser` 0 但 41 项均跳过，缺少两个浏览器。未用浏览器代替原生界面验收。
- Windows `cargo test --locked -j 4 -p waftmail-native --bin waftmail-native -- --test-threads=3` 先 524/5/0、后 526/3/0，均 101。单实例通信两项未再失败，剩余 3 项为 identity / autostart：本任务空程序预检已先创建 native/target，缺 Cargo 的 CACHEDIR.TAG，程序将其判为安装目录。agy 默认 CLI 只读分析建议独立 Windows 输出目录，主会话接受为后续方案，未取得工作区外写入授权；WSL 仅余约 5 GiB，原生缓存已占 4.5 GiB，未复制全套缓存、未伪造标记。
- Windows `cargo build --locked -j 4 -p waftmail-native` 首轮 0。按项目 e2e 副本方式，`cmp` 核对后只在已有 Cargo 缓存根下启动 `--demo settings-compose` 内存邮箱，通过校验 PID 的窗口消息和 PrintWindow 验证。深色 1000×700 与浅色 740×560；第一次反向拖动未命中（外层滚动槽消失后手柄横移 10px），调整测试坐标后证实 200→128→200px、22 行输入跟随、滚轮回顶、拖滑块到底、加粗及保存回读；窄窗下滚后手柄与保存可达。
- 视觉复核和草稿边界 RED：`cargo test --locked -j 4 -p waftmail-native --bin waftmail-native -- placeholder_is_distinct default_text_matches signature_resize_handle signature_in_the_middle` 0/4，退出 101。手柄与滑块重叠、默认 13px 与小四不符、示例文字与实文同色、重开时中段签名被移到末尾。
- GREEN：分离滑块与手柄并留文字边距，共用默认字体/字号、使用主题占位色，草稿仅拆尾部或紧接引用的签名。Windows `cargo test --locked -j 4 -p waftmail-native --bin waftmail-native signature` 76/76（0 ignored，457 filtered），`cargo build --locked -j 4 -p waftmail-native` 成功，均退出 0，构建仍有警告。最终非过滤 `cargo test --locked -j 4 -p waftmail-native --bin waftmail-native -- --test-threads=3` 529/4/0，退出 101：前述三项和 `system::single_instance::tests::a_second_claim_on_the_same_folder_is_handed_to_the_first`，后者为 `Claim::Handed` 断言波动，原因未定。
- 最终 Windows 示例窗口：`.local/preview/interaction-a1e00705/` 浅色窄窗保存、更多入口和图片/链接/名片可见；深色设置页中途关闭，后续消息触发内存示例收件箱归档，未操作真实邮箱，不计该轮深色通过。加页面状态检测单独重测 `.local/preview/interaction-64bc4802/`，退出 0，已看图：深色 200→128→200px，中文加粗 + 22 行、自动跟随、滚轮回顶、滑块拖到底与从最底端回顶、保存提示和回读、字号菜单均可见，滚动不移动工具栏和保存按钮。非真实 Outlook 粘贴或外部投递。
- agy 默认 CLI（退出 0、SUCCESS、无拒绝、模型未暴露）只读建议沿用现有构建及合成数据、窗口验证，覆盖率和真实剪贴板仍为验收阻碍；主会话采纳，未改动检查标准或扩展权限。
- 未运行：真实 Outlook、系统剪贴板、完整 IME 组合输入、真实发信、全工作区窗口集成套件、跨平台、安装包与 CI。原 prefs_e2e 会读写用户系统剪贴板；需隔离会话。Windows 未发现 cargo-llvm-cov / llvm-cov / cargo-tarpaulin，未测覆盖率基线、变化和 80% 门槛。不得以专项通过替代全量或覆盖率。保留工作树内 .local/base、.local/preview、构建目录和 Windows 临时安装器，不清理、不归档、不提交。