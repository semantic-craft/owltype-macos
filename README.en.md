<div align="center">

<img src="Assets.xcassets/Owltype.appiconset/icon_128x128@2x.png" width="96" alt="Owltype app icon">

# Owltype · 法墨输入法

**An open-source macOS Rust input method crafted for everyday typing and AI workflows.**

MSIME Rust Engine · Pinyin / Double Pinyin / Wubi 86 & 98 / Mixed Input · AI Candidates & Jev Reranking · Prompt Snippets · 4-in-1 Installer & Repair Wizard

[![Latest Release: 2.5.17](https://img.shields.io/badge/release-2.5.17-brightgreen)](https://downloads.responsay.com/owltype/releases/2.5.17/Owltype-2.5.17.dmg)
[![macOS 14+](https://img.shields.io/badge/macOS-14%2B-black)](https://responsay.com/owltype/)
[![Apple Silicon](https://img.shields.io/badge/Apple_Silicon-arm64-grey)](#download-and-install)
[![License: GPL-3.0](https://img.shields.io/badge/license-GPL--3.0-blue)](LICENSE.txt)

### [📥 Download Owltype 2.5.17 Installer DMG (Owltype-2.5.17.dmg)](https://downloads.responsay.com/owltype/releases/2.5.17/Owltype-2.5.17.dmg)

[Download & Install](#download-and-install) · [AI Workflows](#built-for-ai-workflows) · [Features](#features) · [Installer & Repair](#installer-and-recovery) · [Feedback](#project-and-feedback) · [中文](README.md)

</div>

---

## Download and install

> **System requirements**: macOS 14.0 (Sonoma) or later · Native Apple Silicon binary; Intel Macs are no longer supported · Signed with Apple Developer ID and notarized by Apple.

| Package | Use case | Immutable 2.5.17 link | Stable latest alias |
| --- | --- | --- | --- |
| **📥 Owltype Installer DMG (Recommended)** | First-time install, upgrades, repair, and full uninstall via the built-in 4-in-1 `OwltypeInstaller.app` wizard | [**Owltype-2.5.17.dmg**](https://downloads.responsay.com/owltype/releases/2.5.17/Owltype-2.5.17.dmg) | [responsay.com/owltype/Owltype.dmg](https://responsay.com/owltype/Owltype.dmg) |
| **📦 Standard PKG Installer** | Standard macOS Installer or managed deployment | [Owltype.pkg](https://downloads.responsay.com/owltype/releases/2.5.17/Owltype.pkg) | [responsay.com/owltype/Owltype.pkg](https://responsay.com/owltype/Owltype.pkg) |
| **🔄 In-place Update PKG** | Direct upgrade over an existing installation while preserving user dictionaries and settings | [Owltype-update.pkg](https://downloads.responsay.com/owltype/releases/2.5.17/Owltype-update.pkg) | [responsay.com/owltype/Owltype-update.pkg](https://responsay.com/owltype/Owltype-update.pkg) |

- **Verification and provenance**: [SHA-256 Manifest](https://downloads.responsay.com/owltype/releases/2.5.17/OWLTYPE-FILE-MANIFEST.sha256) · [SPDX SBOM](https://downloads.responsay.com/owltype/releases/2.5.17/OWLTYPE-SBOM.spdx.json) · [App Provenance](https://downloads.responsay.com/owltype/releases/2.5.17/OWLTYPE-APP-PROVENANCE.txt) · [Latest Release Metadata `latest.json`](https://downloads.responsay.com/owltype/latest.json)
- **In-app updates**: Users on `2.0.10` or later can update directly from **About → Check for Updates** (Sparkle feed: `https://downloads.responsay.com/owltype/v3/appcast.xml`).

### Quick start in 3 steps

1. Download and open [**Owltype-2.5.17.dmg**](https://downloads.responsay.com/owltype/releases/2.5.17/Owltype-2.5.17.dmg), launch **法墨安装器** (`OwltypeInstaller.app`), and click **安装输入法** (Install). Approve the macOS administrator prompt when asked.
2. The installer places the bundle at `/Library/Input Methods/Owltype.app` and converges your current login session without blocking. If Owltype is not yet enabled in your input menu, follow Step 2 in the wizard to enable **法墨** under **System Settings → Keyboard → Input Sources**.
3. Open Owltype Settings, select your preferred input scheme under **键盘输入** (Keyboard), and confirm local dictionary preparation. Everyday typing runs entirely on-device; configure a provider under **AI** only if you want AI assistance.

![Owltype candidate window](docs/screenshots/candidates.png)

---

## Story and positioning

Owltype is a personal hobby project shaped around everyday typing and AI-assisted workflows on macOS.

The project originally started on top of **[RIME / Squirrel (鼠须管)](https://github.com/rime/squirrel)**. Later, inspired by **[Metasequoia IME (`msime` / 水杉输入法)](https://github.com/metasequoiaime/msime)** and its clean Rust input engine and dictionary architecture, Owltype switched its core input engine, SQLite dictionaries, and neural reranking models to Metasequoia IME starting in `2.1.0`, while keeping the personal typing habits, shortcuts, and workflow tweaks formed during earlier RIME-based daily use, alongside built-in `/` slash-command handling, parameterized prompt snippets, and selection tools.

> 💡 **If you are looking for a more comprehensive, full-featured input method across platforms and languages, we strongly recommend downloading upstream [Metasequoia IME (水杉输入法 / MSIME-Apple)](https://github.com/metasequoiaime/MSIME-Apple) directly**; or **[Squirrel (鼠须管)](https://github.com/rime/squirrel)** if you prefer full RIME schema customization. Owltype is primarily an opinionated hobby project built around the author's personal preferences.

---

## Built for AI workflows

| Your workflow | How Owltype handles it |
| --- | --- |
| Follow Chinese text with a `/` command | Pressing `/` commits the active Chinese candidate, switches to English, and outputs an ASCII `/`. You can also switch back to a symbol menu in Settings. |
| Type a variable or skill name in Chinese | In half-width mode, type `$HOME/bin` or `$demo-task` directly. A comma or space returns you to Chinese. To type `¥` or `￥` with Pinyin, enter `rmb`. |
| Summon the AI writing panel from empty composition | Type `/ai` or press `⇧K` to open the AI writing and chat panel. Typing `//` preserves literal slashes so file paths and comments are never swallowed. |
| Switch between editors, terminals, and chat apps | Per-app language memory, default-English app rules, ASCII punctuation in Chinese mode, and optional spacing between Chinese and English. |
| Reuse structured prompts across tasks | Save long prompts as snippets with `{argument}`, defaults, `{clipboard}`, date/time, and `{cursor}` placement, then preview before inserting. |
| Expand templates without opening a panel | Enable automatic expansion with `;;` triggers, or type uppercase `K` followed by the trigger for candidate-confirmed insertion. |
| Bring an existing Raycast snippet library | Import Raycast JSON exports, preview converted dynamic fields, and resolve duplicate items or trigger conflicts locally. |
| Expose templates and delivery to local agents | Built-in opt-in local Agent bridge and `owl-agent-mcp` helper verify peer code signatures over a local UNIX domain socket. |

![Prompt snippets and Raycast import](docs/screenshots/prompt-snippets.jpg)

---

## Features

### 1. MSIME Rust engine and bundled full dictionaries

- **Input schemes**: Full Pinyin, Flypy and other Double Pinyin layouts, Wubi 86 Jidian, Wubi 98, Pinyin-Wubi mixed input, English and mixed Chinese-English typing, and simplified-to-traditional conversion.
- **Bundled SQLite dictionaries and neural reranking**: Ships with pinned (`dict-v2.1.19`) SQLite dictionaries (Pinyin, Wubi 86/98, English, Emoji, and kaomoji) plus dual reranking models (`keyboard-model.bin` and `settled-model.bin`). Confirming setup prepares the dictionaries transactionally on disk while replaying your learned word frequencies and pinned candidates (`⌃⇧P`).
- **4-tab keyboard settings and candidate layout**: Keyboard settings are organized into four horizontal tabs (`方案与状态` / `拼音设置` / `五笔设置` / `标点与习惯`). Candidates default to a vertical 4-item list with Wubi code hints off by default (toggleable in Wubi settings).

### 2. AI candidates, Jev reranking, and AI writing panel

- **Generative AI Candidates (`[AI]`)**: When enabled, a 300 ms typing pause sends bounded pre-composition UTF-16 context and the current input code to append a cloud-generated candidate at the end of the first page.
- **Discriminative Jev Reranking (`[Jev]`)**: Promotes the most contextually appropriate local candidate to the first slot on typing pause without inventing out-of-vocabulary words.
- **AI writing panel and dual-candidate polishing**: Summon via `⌃⇧K`, the status menu, or `/ai`. Includes 4 polishing styles (preserve meaning, formal, concise, expand) with side-by-side dual candidates (`[1]` / `[2]` quick commit) and 6 quick-reply templates, writing back via IMK direct insertion, Accessibility selection replacement, or clipboard fallback.

### 3. Selected-text toolbox (8 actions)

With cloud AI enabled and Accessibility permission granted, the selection toolbar offers eight individually toggleable tools: **Ask Anything**, **Polish**, **Translate**, **Source Verification** (grouped legal, case, and literature portals plus Volcengine Ark / DeepSeek web verification), **Research Assistance**, **Prompt Optimization**, **Task Brief**, and **Publication Formatting**.

### 4. AI settings and model providers

The **AI** settings page is organized into two cards:
1. **Model Providers (Configure just one)**: Five core presets (**Qwen, Doubao, OpenAI, Google Gemini, DeepSeek**) with capability badges plus custom OpenAI-compatible endpoints.
2. **AI Capabilities & Web Search**: Unified toggles for AI candidates, the AI dialog panel, and web search verification.

| Appearance | Keyboard input |
| --- | --- |
| ![Skin picker](docs/screenshots/skins.jpg) | ![Keyboard settings](docs/screenshots/keyboard-settings.jpg) |

---

## Installer and recovery

`Owltype-2.5.17.dmg` includes the standalone **OwltypeInstaller (`OwltypeInstaller.app`)** with a two-step onboarding wizard and a bottom **Maintenance & Uninstall** drawer offering four actions:

1. **Install / Update**: Installs `/Library/Input Methods/Owltype.app` with administrator privileges, converges the active IMK/TIS session without blocking, and guides you through enabling the input source.
2. **Repair Install (Keep dictionaries & settings)**: Reinstalls the bundle and refreshes LaunchServices, InputMethodKit, and TIS registrations while keeping all user data intact.
3. **Clean Repair (Back up data & rebuild)**: Backs up user dictionaries and preferences to `~/Library/Application Support/Owltype-Backups/<timestamp>/`, clears runtime state directories, and performs a clean install.
4. **Complete Uninstall**: Removes `/Library/Input Methods/Owltype.app`, stops running processes, and unregisters input sources, with options to keep, back up, or remove user data.

---

## Recent updates (2.5.17)

See [CHANGELOG.md](CHANGELOG.md) for the full release history.

- **2.5.17 (2026-12-25)** — Add opt-in iCloud Drive replica sync for Quick Snippets: deterministic Rust LWW + tombstone merge (`owl-app-core::template::sync`), first-sync cross-UUID exact-content deduplication, conflict projection reusing `AutomaticConflictTracker`, machine-local `exposedToAgents` isolation, background `NSFileCoordinator` / `DispatchSource` watching with `.icloud` placeholder awareness and idle-boundary live reload, plus a native iCloud sync control strip in Quick Snippets Settings. (#496)

- **2.5.16 (2026-12-21)** — Deep architecture consolidation across host delivery, AI gateway, Agent bridge, and typing/settings internals: unify host text-delivery capability policy, focus scheduling, and target-verified rewrite paste (#483); fix Responses `responseFormat` handling and redirect-safe web search in `OwlLLMTransport` while collapsing duplicate writing skills and shadow E2E tests (#482, #487); extract the zero-new-dependency `owl-agent-contract` crate and batch Agent template/O(1) call-log paths (#481, #484); unify automatic expansion in Rust, retire 71-field `OwlSettingsState` for `@Observable` domain stores, route native keys with atomic configuration, move template projections into Rust sessions, isolate `OwlInputController` collaborators, route test windows to Virtual Stage, and type `OwlAppCore` FFI RPCs (#485, #486, #488, #489, #490, #491, #492).

- **2.5.15 (2026-12-15)** — Remove the voice input subsystem and microphone capability (`NSMicrophoneUsageDescription` and `com.apple.security.device.audio-input`) so Owltype never opens the microphone or forces Bluetooth headphones into HFP mode; keep `agent-bridge` v2 `voiceInputEnabled: false` compatibility and enforce zero microphone/audio-capture APIs via manifest and unit-test guards. (#479)

- **2.5.14 (2026-12-15)** — Deep-domain Agent Bridge (`owltype_snapshot`, `owltype_query`, and opt-in `OwlAgentAllowConfigWrite`-gated `owltype_act` across 8 schema-derived MCP tools with verified parent-process provenance), multicall `--json` CLI inside `Contents/Helpers/owltype-mcp` (symlinkable to `~/.local/bin/owltype` from Settings), centralized `OwlAccessibilityID` + semantic `accessibilityValue` + `AXPress` coverage across Settings and floating panels, and read-only redacted `ax-snapshot`. (#473, #474, #475)

- **2.5.13 (2026-12-12)** — Type `$` directly in Chinese half-width mode. An unfinished Chinese word commits first. Type `${HOME}` or `$(pwd)` and continue in Chinese without a space. A Shift tap ends an unbracketed name when Shift switching is enabled.

- **2.5.2 (2026-11-13)**: Ship Apple Silicon-only app, Rust engine, MCP helper, updater, and installer. Retain macOS 14 and existing resources and features.

- **2.5.0 (2026-11-10)**: Repinned the upstream MSIME engine to `macos-v0.59.1` and updated the official SQLite dictionaries; consolidated all Rust FFI into a single universal `lib/libowl_msime_ffi.a` staticlib reading bundled `Contents/SharedSupport/msime` SQLite resources directly without legacy Rime YAML/Lua/dict seed pipelines; added `.owlPlain` full-row hit areas (enforced by SwiftLint), background loading for templates/provider status/diagnostics without resetting active drafts, minimized Settings window restoration, and shared `OwlFloatingPanel` non-activating focus policy across candidate, status, voice capsule, and Agent delivery panels.
- **2.4.3 (2026-11-08)**: MSIME Right Option single-key hold gesture for voice input (with Space hands-free lock and `Option + key` chord yield); streamlined cloud Voice ASR routes for OpenAI (`gpt-transcribe`), Google Gemini (`gemini-3.5-transcribe`), and OpenAI Account Login (Codex CLI ChatGPT Dictation) with automatic provider profile fallback; removed Grok/xAI preset and legacy error strings.
- **2.4.2 (2026-11-08)**: 4-in-1 unified installer wizard (`OwltypeInstaller.app`) with two-step onboarding and repair/clean-repair/uninstall drawer; non-blocking file commit and IMK/TIS session convergence (#411); Wubi code hint off by default, vertical 4-candidate default, and horizontal 4-tab keyboard settings bar (#410); Kotone reply contract v1 validation (#409).
- **2.4.1 (2026-11-03)**: 3-card AI settings layout, core LLM provider presets, cloud Voice ASR presets with automatic API key reuse, voice callback generation isolation, and Kotone v1 cancellation and error-code alignment (#401, #402, #404).
- **2.4.0 (2026-11-03)**: Generative `[AI]` candidates and discriminative `[Jev]` reranking (#392, #395); cloud Voice ASR with non-activating capsule HUD, personal hotword injection, and DeepSeek polishing (#393, #396, #398); `/ai` writing panel with dual-candidate multi-style polishing (#394, #397).

---

## Privacy boundary

- **Everyday typing stays on-device**: Keystrokes, composition, candidate ranking, dictionary preparation, and snippet expansion run locally without uploading your typing data.
- **Cloud AI is off by default**: Network requests occur only when you explicitly trigger a selection action or the AI writing panel, or when you separately enable opt-in AI Candidates. Owltype never requests or accesses the microphone.
- **Strict context bounds**: Requests include only the text or prompt you submit (or bounded pre-composition UTF-16 context when AI Candidates is active). Owltype never captures screenshots, unrelated windows, or browsing history.
- **API keys live in macOS Keychain**: Secrets are stored in the system Keychain, never in plain-text preference files.

See [PRIVACY.md](PRIVACY.md) and [SECURITY.md](SECURITY.md) for details.

---

## Project and feedback

- **Installer downloads**: [Website & Downloads](https://responsay.com/owltype/) · [Direct DMG Download (2.5.17)](https://downloads.responsay.com/owltype/releases/2.5.17/Owltype-2.5.17.dmg) · [Direct PKG Download (2.5.17)](https://downloads.responsay.com/owltype/releases/2.5.17/Owltype.pkg)
- **Issues & testing feedback**: [GitHub Issues](https://github.com/semantic-craft/owltype-macos/issues). When reporting an issue, please include your Owltype version (for example, `2.5.17`), macOS version, chip architecture, host application, and steps to reproduce.
- **Progress page**: [Alignment & Delivery Progress](progress/index.html)
- **Windows edition**: [semantic-craft/owltype-win](https://github.com/semantic-craft/owltype-win) (maintained independently).

---

## Provenance, acknowledgments, and license

Licensed under **GPL-3.0**; see [LICENSE.txt](LICENSE.txt).

Owltype stands on the shoulders of many open-source input methods, dictionaries, and libraries. Its macOS frontend originally derived from [RIME Squirrel](https://github.com/rime/squirrel) and [librime](https://github.com/rime/librime). Starting in `2.1.0`, the input core uses the [Metasequoia IME (MSIME)](https://github.com/metasequoiaime/msime) Rust engine (currently pinned to engine `macos-v0.61.0` and dictionary release `dict-v2.1.19`), and shipped builds no longer bundle or link `librime`. See [PROVENANCE.md](PROVENANCE.md) and [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) for complete lineage and third-party license notices.

### Acknowledgments

- **Core engine and frontend foundations**:
  - **[Metasequoia IME (`msime` / 水杉输入法)](https://github.com/metasequoiaime/msime) & [MSIME-Apple](https://github.com/metasequoiaime/MSIME-Apple)** (GPL-3.0): Inspired Owltype's Rust architecture and provides the core Rust input engine, lattice decoder, and runtime foundation. Visit [MSIME-Apple](https://github.com/metasequoiaime/MSIME-Apple) for the full-featured upstream release.
  - **[chinese-ime-lm](https://github.com/metasequoiaime/chinese-ime-lm)** (Apache-2.0): Neural language model reference implementation and `model-v1` reranking weights trained on Chinese C4 (ODC-BY) and LCCC (MIT).
  - **[Squirrel (鼠须管)](https://github.com/rime/squirrel)** (GPL-3.0): The macOS InputMethodKit frontend from which Owltype originally derived.
  - **[RIME / librime (中州韻输入法引擎)](https://github.com/rime/librime)** ([rime.im](https://rime.im), BSD-3-Clause): The historical engine foundation that shaped Owltype's input habits and schema conventions.
- **Dictionaries, tables, and linguistic resources**:
  - **[msime-dictionary (水杉词库)](https://github.com/metasequoiaime/msime-dictionary)** (`dict-v2.1.19`): Bundled SQLite dictionaries for Pinyin, Wubi 86/98, English, Emoji, kaomoji, and n-gram context tables.
  - **[rime-ice (雾凇拼音, iDvel)](https://github.com/iDvel/rime-ice)** (GPL-3.0): Core upstream source for Pinyin vocabulary, word frequencies, English supplements, Emoji mappings, and schema conventions.
  - **[rime-wubi86-jidian (极点五笔 86, KyleBing)](https://github.com/KyleBing/rime-wubi86-jidian)** (Apache-2.0): Wubi 86 base table.
  - **[98wubi-tables (yanhuacuo · 98五笔小组)](https://github.com/yanhuacuo/98wubi-tables)** (Unlicense) and **[fcitx5-table-extra](https://github.com/fcitx/fcitx5-table-extra)** (GPL-3.0-or-later): Wubi 98 base and supplemental tables.
  - **Flypy (小鹤双拼 / 小鹤音形)**: Double Pinyin layout and auxiliary code reference.
  - **[OpenCC (BYVoid)](https://github.com/BYVoid/OpenCC)** (Apache-2.0): Simplified-Traditional Chinese conversion tables and configurations.
  - **[jieba (结巴分词, fxsjy)](https://github.com/fxsjy/jieba)** (MIT), **[mozillazg/pinyin-data](https://github.com/mozillazg/pinyin-data)** (MIT), **[mozillazg/phrase-pinyin-data](https://github.com/mozillazg/phrase-pinyin-data)** (MIT), and **[mozillazg/python-pinyin](https://github.com/mozillazg/python-pinyin)** (MIT): Clean-room seed word frequencies and character/phrase Pinyin annotations.
  - **[SCOWL (Kevin Atkinson, en-wl/wordlist)](https://github.com/en-wl/wordlist)**, **[Google Web Trillion Word Corpus (Peter Norvig)](https://www.norvig.com/ngrams/count_1w.txt)**, and **[ECDICT (skywind3000)](https://github.com/skywind3000/ECDICT)** (MIT): English word lists, word frequencies, and candidate glosses.
  - **[aoguai/rime_kaomoji_dict](https://github.com/aoguai/rime_kaomoji_dict)** (MIT) and **[Unicode Emoji / CLDR](https://unicode.org/Public/emoji/17.0/)** (Unicode-3.0): Kaomoji catalog and Emoji English annotations.
  - **[modood/Administrative-divisions-of-China](https://github.com/modood/Administrative-divisions-of-China)** (WTFPL): Chinese administrative division place names.
  - **[Chinese Wikipedia (`zhwiki` dump)](https://dumps.wikimedia.org/zhwiki/)** (CC-BY-SA 4.0): Corpus source for bigram and trigram context statistics.
- **Frameworks and protocols**:
  - **[Sparkle](https://github.com/sparkle-project/Sparkle)** (MIT): macOS in-app update framework.
  - **[rmcp (Official Model Context Protocol Rust SDK)](https://github.com/modelcontextprotocol/rust-sdk)** (Apache-2.0) and the Rust open-source crate ecosystem (see [`THIRD-PARTY-CRATES.md`](rust/crates/owl-agent-mcp/THIRD-PARTY-CRATES.md)).
