# P2 批次 C 报告：设置梳理（检查器分组、应用偏好、一个声音概念、样式页）

2026-11-26 · 分支 `p2-editing`，未提交。与批次 A（时间线编辑，另一位同事）并行；本批没有改 `state.ts`、`model.ts`、`timeMap.ts`、`history.ts`、`EditorTimeline.tsx`，**`App.tsx` 一行没改**（偏好设置入口挂在 `Toolbar.tsx` 和 Home 上）。

## 1. 结论

- **场景检查器**拆成 6 个可折叠分区：画面 / 文字 / 声音 / 时长与编排 / 图层 / 数字人。每个分区折叠时标题行显示一行摘要（如 `视频 · life-tone-4s.mp4 · 定格`、`旁白 · Kokoro zf_001`、`随旁白 · 最短 1.0 秒`），展开/折叠按分区记在本机（localStorage `vimmer-inspector-sections`）。默认：前四个展开，图层、数字人折叠；在时间线上选中图层或关键帧时，对应分区（及“高级”）自动展开。每个分区里少用的字段放在“高级”折叠里，**场景已设了值的“高级”会自动展开**，不会把在用的设置藏起来。旧表单的每个字段都有新位置（第 2 节）。
- **应用偏好设置**（仅桌面应用）：工具路径、新工程默认旁白引擎、后台合成开关、渲染默认值、工程文件夹，以及只读的工具状态列表。存在应用自己的 `preferences.json`（后台合成开关原本就存在这个文件里），不进时间线。优先级：**偏好设置 > 本进程环境变量 > 登录 shell 的同名变量 > 内置默认**；环境变量仍是后备，旧的配置不受影响。每个值旁边显示来源。所有消费者都经同一组访问函数，每次调用时读当前偏好，改了**无需重启**（第 3 节）。
- **一个场景一个声音**：声音分区里一个四选一 —— 合成旁白 / 录音 / 音频文件 / 无 —— 只显示所选来源的控件，写的仍是原来的 `narration` / `audio` 两个字段，**模型没有任何改动**；录音文件从不删除，只从场景上拿下（第 4 节）。视频原声 `video.volume` 作为单独的“视频原声”控件放在声音分区。
- **样式页**：“Brand”页签改名“样式 Style”，页内分组为 本片样式说明 / 品牌 Brand kit / 默认文字 / 画面氛围 · 全片 / 数字人讲解人 · 全片 / 插入模板场景，数据与行为不变（第 5 节）。
- 测试：Rust 偏好优先级与持久化（表驱动）；Node 测试 `test/editor-inspector.test.ts`（声音来源映射、遍历 `fixtures/*.json` 每个组合的往返、分区摘要），已加入 `test:motion`；模拟开发壳提供偏好命令。全部命令通过（第 7 节）。

## 2. 旧表单字段 → 新位置

旧表单顺序为 `Inspector.tsx` 中 `SceneEditor` 的顺序。“高级”= 该分区内的折叠块。

| # | 旧字段（旧标题） | 新位置 | 备注 |
|---|---|---|---|
| 1 | 标题 “Scene i of n” | 分区上方标题行 | 加显场景 id |
| 2 | ID | 时长与编排 → 高级：场景 ID | |
| 3 | 时长策略（自动/随旁白/随素材/固定）、说明、原因、Duration / 最短时长（及其“高级：最短时长”） | 时长与编排 | 组件原样搬移（`DurationFields`） |
| 4 | 模板参数（Template: …） | 文字（最上） | |
| 5 | Text | 文字 | `data-scene-text` 保留 |
| 6 | 台词 Spoken line（有 narration 时） | 声音 → 合成旁白 | `data-spoken-line` 保留 |
| 7 | 关键词高亮 Highlights 输入、★ 高亮选中的字、高亮标签 ×、关键词用黄色 | 文字 | 提示文字“品牌的 Accent 色”改为“样式的 Accent 色” |
| 8 | 文字 Text（字号/位置/分页 `TextLayoutFields`） | 文字 → 高级：版式、描边与底框 | |
| 9 | 分页列表 `PageList` | 文字 | |
| 10 | Text style（描边/底框/阴影 `TextStyleFields`） | 文字 → 高级：版式、描边与底框 | |
| 11 | Background（Image / Video clip） | 画面 | `data-scene-background` 保留 |
| 12 | 视频片段：Video、Trim start、Trim end、Speed、When shorter、Fit | 画面 | `ClipFields` 原样 |
| 13 | 视频片段：Volume | **声音 → 视频原声 Clip sound**（滑块 + 静音） | 图层里的视频片段仍在 `ClipFields` 里显示 Volume（新参数 `hideVolume` 只用于场景背景） |
| 14 | Image | 画面 | |
| 15 | Motion | 画面 | 有关键帧时提示“replaced by the keyframes” |
| 16 | 画面氛围 Look（本场景） | 画面 → 高级：氛围、关键帧 | |
| 17 | 数字人讲解人（本场景，`SceneAvatarFields`） | 数字人 | |
| 18 | 图层（`LayerPanel`） | 图层 | 选中图层时自动展开 |
| 19 | Transition in：Type、Duration | 画面 | |
| 20 | Keyframes：+ Keyframe at playhead、列表、选中关键帧的 Scale/Opacity/X/Y/Rotation/Ease、Delete keyframe | 画面 → 高级：氛围、关键帧 | 选中关键帧时自动展开 |
| 21 | 朗读 Narration 复选框“Narrate the text” | 声音 → 声音来源：勾选 = 合成旁白，取消 = 无 | |
| 22 | 声音 Voice（`VoicePicker`） | 声音 → 合成旁白 → 音色 | |
| 23 | 试听 Listen（`ListenButton`） | 声音 → 合成旁白 | |
| 24 | 本幕音频说明文字 | 声音 → 高级（偏移、移到旁白音轨）里的说明 | |
| 25 | 🎙 录这一幕（`SceneRecorder`） | 声音 → 录音 | 没有录音时录音器直接展开；另有“🎙 提词器：录整段旁白…”入口 |
| 26 | 本幕音频 Source | 声音 → 音频文件（主控件）；录音时在 声音 → 录音 → 高级：文件 | |
| 27 | Offset | 声音 → 高级 | 有偏移时高级自动展开 |
| 28 | Remove audio | 声音来源选“合成旁白”或“无” | 只拿下，不删文件 |
| 29 | Add audio | 声音来源选“音频文件” | 见第 4 节：选好文件前不写入 |
| 30 | 移到旁白音轨 | 声音 → 高级 | `data-move-to-track` 保留 |
| 31 | Sound effects | 声音 → 音效 | |
| 32 | Arrange：Move up / Move down / Duplicate / Delete、+ Add scene at end | 时长与编排 → 编排 | |

保留的 data 属性：`data-scene-text`、`data-spoken-line`、`data-highlights`、`data-highlight-selection`、`data-highlight-chip`、`data-keyword-yellow`、`data-scene-background`、`data-move-to-track`、`data-duration-mode`、`data-mode`、`data-mode-hint`、`data-mode-why`、`data-duration-advanced`、`data-scene-duration`、`data-clip-field`、`data-tab="brand"`、`data-brand-panel`、`data-brand-load`、`data-brand-color`、`data-insert-template`、`data-scene-record`、`data-scene-recorder`。新增：`data-scene-editor`、`data-section`、`data-section-summary`、`data-advanced`、`data-voice-source`、`data-voice-choice`、`data-voice-file`、`data-clip-volume`、`data-record-all-from-scene`、`data-style-group`、`data-preferences`、`data-pref`、`data-prefs-status`、`data-tool`、`data-open-preferences`。仓库里的测试和 `selftest.tsx` 不依赖检查器的选择器（已查）。

### 文件拆分

- `editor/src/components/Inspector.tsx`（1074 → 约 330 行）：页签、字幕页、音乐页；从 `./fields` 再导出字段原件，旧的 `from "./Inspector"` 仍可用（各面板已改为直接从 `./fields` 引入，避免循环依赖）。
- `components/fields.tsx`（新）：`Field`、`Empty`、`RefText`、`MediaInput`、`CommitNumField`、`NumField`（原样搬出）。
- `components/inspector/`（新）：`SceneEditor.tsx`（组合分区）、`Section.tsx`（可折叠分区与“高级”）、`PictureSection.tsx`、`TextSection.tsx`、`VoiceSection.tsx`、`TimingSection.tsx`、`inspector.css`。
- `editor/src/inspectorModel.ts`（新，纯函数）：声音来源映射与分区摘要。
- 小改：`ClipFields.tsx`（`hideVolume`）、`SceneRecorder.tsx`（可选 `keepPatch`、`startOpen`、`script`；默认行为不变）。

## 3. 应用偏好设置

### 3.1 存储

`<应用配置目录>/preferences.json`（macOS：`~/Library/Application Support/<identifier>/preferences.json`），即后台合成开关原来所在的文件。旧文件（只有 `backgroundNarration`）照常读；未知键在保存时保留；未设的项不写出。文件读不了按默认值。

### 3.2 每一项与优先级

| 偏好（键） | 作用 | 生效顺序（左边优先） |
|---|---|---|
| ffmpeg（`ffmpeg`） | 所有转码、探测、预览代理、录音转换、缩略图 | 偏好（路径；裸名在登录 shell 的 PATH 上找）> 登录 shell PATH 上的 `ffmpeg`（以前没有环境变量，行为同以前） |
| whisper-cli（`whisperCli`） | 自动字幕、逐字字幕、识别视频原声、对齐 | 偏好 > `$VIMMER_WHISPER_CLI`（进程）> 同名变量（登录 shell）> PATH 上的 `whisper-cli` |
| whisper 模型（`whisperModel`） | 同上 | 偏好 > `$VIMMER_WHISPER_MODEL` > 登录 shell > `~/.local/share/vimmer/models/ggml-large-v3-turbo-q5_0.bin` |
| Kokoro Python（`kokoroPython`） | Kokoro 合成 | 偏好 > `$VIMMER_KOKORO_PYTHON` > 登录 shell > `~/.local/share/vimmer/kokoro-venv/bin/python` |
| Kokoro 模型（`kokoroModels`） | Kokoro 合成 | 偏好 > `$VIMMER_KOKORO_MODELS` > 登录 shell > `~/.local/share/vimmer/models/kokoro` |
| Claude 助手 Python（`llmPython`） | 文案生成、费用估算的预检、编辑助手 | 偏好 > `$VIMMER_LLM_PYTHON`（进程）> 登录 shell（**新增**：以前桌面应用只看进程环境）> `~/.local/share/vimmer/llm-venv/bin/python` |
| 新工程默认旁白引擎（`newProjectEngine`） | 新建空白工程、文案生成的工程：写进时间线 `settings.tts.engine` | 只有设了偏好才写入；不设时新工程不写引擎，渲染照旧按 `$VIMMER_TTS`，否则 Kokoro。面板显示当前会用的引擎及来源。已有工程、导入的工程不受影响；生成时的旁白估算也用这个引擎 |
| 后台合成（`backgroundNarration`） | 后台提前合成旁白 | 偏好（默认开）。旁白栏的开关写同一项；在偏好里改会立即开/停 |
| 分块长度（`chunkMs`）、图片并行数（`imageJobs`）、渲染并行数（`renderJobs`） | 渲染 | 渲染面板里为该文件改过的值 > 偏好 > CLI 默认（30 s / 4 / 2）。`render_defaults` 返回偏好值，面板的“默认”占位显示它 |
| 工程文件夹 | Home 的工程列表 | 仍存在 `studio.json`（原样），偏好面板调用原有的 `studio_settings` / `set_projects_root`；Home 底部的原控件保留 |
| API key | — | **不存储**。状态列表只显示是否找到、来自进程环境还是登录 shell |

`VIMMER_TTS`（旧工程无 `settings` 时的本机默认引擎）没有并入偏好：它是“本机默认”，而偏好项按任务只管“新工程”。

校验：引擎只能是 kokoro/say；分块长度 ≥ 1000 ms；并行数 1–32；路径去空白，空串即“未设”。

### 3.3 一个访问入口（改了即生效）

`desktop/src-tauri/src/prefs.rs`：

- `render::vimmer_env(name)`（所有调度配置都用它查 `VIMMER_*`）现在先问 `prefs::env_override(name)`，再进程环境，再登录 shell。因此**渲染、渲染前检查、resolve、后台合成、试听、数字人生成、按旁白对齐、识别视频原声**都经它取 whisper / Kokoro 路径。
- `prefs::ffmpeg()` 取代所有 `find_in_path("ffmpeg", …)`。
- `prefs::llm_helper()` 取代所有 `LlmHelper::locate(None)`。
- 这些函数每次调用读内存里的当前偏好（保存时更新），无需重启。媒体队列原来启动时定下 ffmpeg，现在每个任务取一次。

改动的调用点：

| 文件 | 改动 |
|---|---|
| `render.rs` | `vimmer_env` 先查偏好；新 `shell_var`；`SHELL_VARS` 加 `VIMMER_LLM_PYTHON`；`render_options` 的机器默认来自偏好（新 `render_options_with`）；`render_defaults` 返回偏好值；`check_with_public_dir`、`start_render` 的 ffmpeg |
| `resolve.rs` | `measure_env` 的 ffmpeg |
| `narration.rs` | 试听的 ffmpeg |
| `align.rs` | 对齐的 ffmpeg |
| `avatar.rs` | 数字人生成的 ffmpeg |
| `beats.rs` | 节拍检测的 ffmpeg |
| `assets.rs` | `import_asset`、`clip_audio` 的 ffmpeg |
| `recording.rs` | `save_recording` 的 ffmpeg |
| `media.rs` | 媒体队列（预览代理等）每个任务取 ffmpeg |
| `studio.rs` | `studio()` 的 ffmpeg（探测、缩略图、导入）；新 `create_with_engine`，`create_project` 命令写入新工程引擎 |
| `generate.rs` | `estimate` 与 `start_generate` 的 Python（`llm_helper`）；生成的引擎；`make_project` 写入新工程引擎 |
| `assistant.rs` | 编辑助手的 Python（`llm_helper`） |
| `synth.rs` | 开关改由 `prefs` 读写；新 `apply_enabled` |
| `main.rs` | 启动时 `prefs::init`；注册 `get_preferences`、`set_preferences`、`preferences_status` |

`rust-core/` 没有改：`KokoroSpeech::locate`、`WhisperCli::locate`、`LlmHelper::locate` 本来就接受显式路径。

### 3.4 状态列表（只读）

`preferences_status`（在后台线程跑）：ffmpeg（`-version` 第一行）、whisper-cli（`WhisperCli::locate` 的路径与模型文件；找不到时显示它的原错误，含安装说明）、Kokoro（`KokoroSpeech::locate`，Python 版本、模型目录；找不到时显示含 `KOKORO_INSTALL_HINT` 的错误；zh/en/ja 缺模型逐条列出）、Claude 助手 Python（`LlmHelper::locate` 的错误，含 `install_llm.sh`）、`ANTHROPIC_API_KEY`（是否找到及来源，缺时显示原有提示）、macOS `say`。

### 3.5 界面

`editor/src/studio/PreferencesDialog.tsx`（新）、`editor/src/prefs.ts`（新，类型与命令）、`studio/prefs.css`。入口：编辑器工具栏“偏好设置”（只在有 Projects 按钮即桌面应用时出现）、Home 顶栏“偏好设置”（关闭后刷新 Home，工程文件夹可能变了）。对话框经 portal 挂在 body 上（工具栏有 `backdrop-filter`，否则遮罩被限制在工具栏里——实测发现并修复）。

## 4. 一个场景一个声音

### 4.1 读取（与渲染一致）

| 场景数据 | 显示为 |
|---|---|
| `audio` 有值，文件（按 id 引用时取其当前路径）在 `assets/recordings/` 下 | 录音 |
| `audio` 有值，其他文件（或还没填路径） | 音频文件 |
| 无 `audio`，`narration` 有值 | 合成旁白 |
| 都没有 | 无 |

`audio` 与 `narration` 同时存在时渲染只播 `audio`（`vimmer check` 报 `audio.narration_ignored`），所以显示为录音/音频文件。

### 4.2 选择写什么

| 选择 | `scene.audio` | `scene.narration` | 说明 |
|---|---|---|---|
| 合成旁白 | 置 `null` | 保留；没有就用本次会话记住的；再没有就 `{ "voice": null }` | |
| 录音 | 本次会话记住的录音 | 置 `null` | 没有记住的录音时**什么都不写**，录音器展开；保留一次录音时写 `audio = 录音`、`narration = null`（同一步撤销，可同时拉长场景，与以前一样） |
| 音频文件 | 本次会话记住的文件 | 置 `null` | 没有记住的文件时**什么都不写**，显示文件框；第一次输入/选择路径时写 `audio = {source, offset_ms: 0}`、`narration = null`（以前 “Add audio” 会先写一个空路径的 `audio`，现在不再写空路径） |
| 无 | 置 `null` | 置 `null` | |

- 切换走时，被清掉的 `narration`（音色、台词）、录音、文件（含偏移）按场景 id 记在本次编辑会话里，切回来原样恢复；撤销也能恢复。记忆不写进工程，刷新页面后消失（撤销历史同理）。
- **录音文件从不删除**：选别的来源只是把 `audio` 指向别处/置空，文件仍在工程 `assets/recordings/` 里（素材面板可见，可再选回）。
- 同时有文件和（被忽略的）旁白的旧场景：切到别的来源再切回文件后，旁白不再写回（它本来就不起作用，检查也建议删掉），但仍在会话记忆里，切到“合成旁白”即恢复。
- 录音模式的提词文本：场景还有旁白时用台词，否则用屏幕文字；若旁白刚被切走，用记住的台词。
- 视频原声 `video.volume`：不属于上面四选一，任何选择都不改它；声音分区里单独一个滑块（0 = 静音，写回时 0 去掉该键，与以前一致）。
- 实现：`editor/src/inspectorModel.ts` 的 `voiceSourceOf`、`chooseVoiceSource`、`withVoiceFile`。

## 5. 样式页（原 Brand 页签）

- 页签名 “Brand” → “样式 Style”（`data-tab="brand"` 不变）。
- 页首一段“本片样式 · This video's style”：说明这是这个视频所有场景的默认外观、保存在工程里、某一幕自己的设置优先。
- 分组（只改组织和标题，数据、动作、brand.json 读写都不变）：
  1. 品牌 Brand kit：Load/Save/Clear brand.json、Colors、Fonts、Logo；
  2. 默认文字 Default text：Text style、文字版式 Layout（原“文字 Text”）；
  3. 画面氛围 Look · 全片（从页尾移上来；说明里指向“场景 → 画面 → 高级”的单场景覆盖）；
  4. 数字人讲解人 · 全片（原来夹在 Logo 与 Text style 之间）；
  5. 插入模板场景（明确写“不是样式，是加一个场景”）。
- 这样“全片默认”（样式页）与“单场景覆盖”（场景页的画面/文字/数字人分区）两处成对，对应整改方案 3.1 “氛围、数字人各有全局和单场景两处”。

## 6. 模拟开发壳

- `studio/fake.ts` 末尾追加 `createFakePreferences()`：内存里的偏好；假装的机器上 Kokoro Python 来自登录 shell、whisper 未安装、没有 API key；设了路径的工具变成“已找到”。
- `studio/app-dev.tsx`：`get_preferences`、`set_preferences`（后台合成开关同步到假后台合成）、`preferences_status`；`set_background_narration` 也写入假偏好；`?noPrefs` 模拟没有这些命令的旧壳。两处都是追加式修改。

## 7. 验证

### 7.1 命令

| 命令 | 结果 |
|---|---|
| `env -u CARGO_TARGET_DIR cargo test`（`desktop/src-tauri/`） | 102 passed, 2 ignored（新增 `prefs::tests` 6 个：`precedence_table`、`new_project_engine_precedence`、`render_defaults_follow_the_preferences`、`bad_values_are_refused_and_blanks_unset`、`persistence`、`new_projects_get_the_engine_only_when_set`） |
| `cargo build`（同上） | 2 个警告，均非本批引入：`media.rs` 未用的 `UNREADABLE_MANIFEST`、`studio.rs` 未用的 `save` |
| `rust-core` | 未改动，未运行（黄金文件未动） |
| `npm run typecheck` | 通过 |
| `npm run typecheck:editor` | 通过 |
| `npm run test:motion` | 362 passed（含新 `test/editor-inspector.test.ts` 5 个） |
| `npm run editor:build` | 通过 |

### 7.2 在模拟开发应用里看过（`/src/studio/app-dev.html`，1280×860）

- Home 顶栏和编辑器工具栏都有“偏好设置”；对话框：工具路径带来源徽标（Kokoro Python 显示“登录 shell $VIMMER_KOKORO_PYTHON”），填 whisper-cli 路径保存后显示“已保存，已生效”，状态列表 whisper-cli 由 ✗ 变 ✓、来源“偏好设置”；缺失项显示安装提示；API key 只显示“未找到”。
- 一个工程里 4 个场景：场景 1 视频背景 + 合成旁白 + 视频原声 60%；场景 2 录音（先看到待录状态的录音器，再看到已有录音 `assets/recordings/scene-02-1.wav` 的显示与“高级：文件、偏移、移到旁白音轨”）；场景 3 音频文件；场景 4 无。
- 全部折叠后的摘要：`画面 视频 · life-tone-4s.mp4 · 定格`、`文字 “西安钟楼”`、`声音 旁白 · say 默认音色 · 视频原声 60%`、`时长与编排 随素材 · 最短 1.0 秒 · 成片 1.5 秒`、`图层 无图层`、`数字人 未设置`。
- 样式页分组标题按第 5 节显示。控制台无错误。

### 7.3 桌面应用手动测试脚本（未执行，见第 8 节）

1. `cd desktop && npx tauri dev`。Home 顶栏点“偏好设置”：状态列表应列出 ffmpeg、whisper-cli、Kokoro、Claude 助手 Python、ANTHROPIC_API_KEY、say；与 `which ffmpeg`、`echo $VIMMER_KOKORO_PYTHON` 对照路径和来源。
2. 在 Kokoro Python 填一个不存在的路径，保存，点“重新检测”：Kokoro 变 ✗，提示含 install_kokoro.sh。打开一个有旁白的工程，等后台合成：旁白栏应显示 Kokoro 不可用；点“试听”应报同样的错误。回偏好点“清除”并保存：不重启，试听恢复。
3. ffmpeg 填 `/nonexistent/ffmpeg` 保存：导入一段视频应失败并报 ffmpeg；清除后恢复。
4. 新工程默认旁白引擎选 say，保存；新建空白工程，打开其 `timeline.json`：应有 `"settings": {"tts": {"engine": "say"}}`。改回“不指定”，再新建：没有 `settings`。
5. 渲染并行数设 3，保存；打开渲染面板：“默认”占位应为 3（面板在应用启动时取默认值，若仍显示旧值，重开编辑器窗口；渲染本身每次调用时读偏好）。渲染一次，看日志/进度确认并行数。
6. 关闭后台合成，保存：旁白栏的开关应同时关闭；再在旁白栏打开，重开偏好对话框：勾选应为开。
7. 工程文件夹 Change… 到一个新目录：Home 关闭对话框后刷新列表；Home 底部的原控件仍可用。
8. 退出应用，查看 `~/Library/Application Support/<identifier>/preferences.json`：只含设过的键；重启后各值保留。
9. 场景页：选一个有录音的场景，切到“无”，确认 `assets/recordings/` 下文件仍在；再切回“录音”，录音回来；⌘Z 也能回到之前。用麦克风录一次“录这一幕”，保留：`narration` 应被清掉，`audio` 指向新录音。

## 8. 没有验证的

- 没有运行真正的桌面应用（Tauri 窗口）：偏好命令、状态检测在真实机器上的输出、文件对话框选路径、改路径后不重启生效，都只由 Rust 单元测试和模拟壳覆盖；`prefs::status()` 本身没有自动测试（依赖本机工具）。
- 没有用真实麦克风录音（模拟浏览器里只看了录音器界面和已有录音的显示）。
- 渲染面板的“默认”占位来自应用启动时取的 `render_defaults`，偏好改动后要重开编辑器才更新显示（`App.tsx` 属于批次 A，没有为此加刷新）；实际渲染每次都读当前偏好，不受影响。
- 批次 A 正在改 `App.tsx`、`state.ts` 等文件；本报告的命令结果是在其进行中的版本上跑的，均通过。
