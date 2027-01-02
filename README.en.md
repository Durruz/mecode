# Mecode: AI coding agents on Windows and Linux

[Русский](README.md) · **English** · [Website](https://durruz.github.io/mecode/en/)

**Chat with agents, project files, Git and a terminal in one window.** Let Codex look into a problem, hand the task to Claude Code or FreeHand and check the result next to the conversation.

<a href="https://github.com/Durruz/mecode/releases/download/v0.15.10/Mecode_0.15.10_x64-setup.exe"><img src="docs/download-en.svg" width="384" alt="Download Mecode 0.15.10 for Windows x64"></a>

**Linux (still 0.15.2):** [x86_64](https://github.com/Durruz/mecode/releases/download/v0.15.2/Mecode_0.15.2_x86_64.AppImage) · [ARM](https://github.com/Durruz/mecode/releases/download/v0.15.2/Mecode_0.15.2_aarch64.AppImage) · [how to start it](docs/LINUX.md) (in Russian)

[![main checks](https://github.com/Durruz/mecode/actions/workflows/tests.yml/badge.svg?branch=main)](https://github.com/Durruz/mecode/actions/workflows/tests.yml)

[What’s new in 0.15.10 (Russian)](docs/RELEASE-0.15.10.md) · [User guide](docs/en/USER-GUIDE.md) · [Settings](docs/en/SETTINGS.md) · [All releases](https://github.com/Durruz/mecode/releases) · [Report a bug](https://github.com/Durruz/mecode/issues/new)

In **Mecode 0.15.10**, open [Shtab](docs/en/USER-GUIDE.md#shtab) to see who is working and who needs a reply. Jump into a chat, open Dot or Claude Duet, or move tasks between columns.

The interface is in English and Russian. You choose the language on the first launch, or later in **Settings → General**.

![The Mecode canvas: a note with the plan, Claude and Codex chats connected by wires, and the project site](docs/screenshots/board-en.png)

## The canvas

Claude writes the code, Codex reviews it, and the plan and the project site are open next to them. Everything lies on one canvas, and every chat has its own agent.

1. Click **Canvas** at the top or press Alt+4. Create a chat with the button below or drag an existing one from the list on the left.
2. Drag from the dot on any side of a card to another chat. A wire appears.
3. Write to the second chat, for example “Check this”. Its agent gets your message together with the latest reply of the first one.

Wires also pass notes and site addresses. To ask everyone at once, select the cards and click **Discuss together**.

**A chain of chats.** Click a wire, turn on **Wait for the answer** and write a task. When the first chat answers, the second one starts by itself. In the picture one agent split the task, two did their parts and the fourth reviewed both, after a single message from a person.

<img src="docs/screenshots/board-chain-en.png" width="640" alt="A scheme on the canvas: Claude splits the task, Codex writes the code, DeepSeek writes the tests, another Claude reviews both">

[Everything you can do on the canvas](docs/en/USER-GUIDE.md#chat-canvas)

**Run recording** shows who worked when, what was passed on and where it broke. You can repeat the work from any step.

![A run recording on the canvas: tracks of the participants and what they passed on](docs/screenshots/replay-en.png)

## Reviewing an agent's work

The **Changes** tab (**Alt+3**) holds everything you need to accept the work: how the run went, the tests and the files with their differences. Point at a line, click **+** and write a comment. **Request changes** sends all comments to the agent at once. [More](docs/en/USER-GUIDE.md#reviewing-an-agents-work)

![The Changes tab: the tests passed, the difference in a file, a comment on a line and the Request changes and Accept buttons](docs/screenshots/changes-en.png)

## A slower limit

**Settings → Context optimization** measures how many tokens every Claude and Codex request takes and shows what can be left out. In our measurements a short skill list made Claude requests 17% smaller, and helpers on Haiku instead of Sonnet did the same task at 2.3 times lower cost. [All measurements](docs/en/SETTINGS.md#context-optimization)

<img src="docs/screenshots/context-en.png" width="640" alt="Request size: Claude 28.9K tokens with default settings and 23.1K now, Codex 14.3K and 12.9K">

## Mecode on a phone

The phone opens the same window as the computer, canvas included. It works at home and over mobile internet: turn on **Settings → Phone** and point the camera at the QR code. [Connecting and security](docs/en/PHONE.md)

<img src="docs/screenshots/phone-en.png" width="480" alt="Mecode on a phone: a chat with Claude and the canvas with chats">

## An agent at the computer

An agent can work in programs for you: open a window, read it, press a button, type text. Mecode asks about every new program. Banks, passwords, administrator windows and the command line are always off limits. [How to turn it on](docs/en/USER-GUIDE.md#computer-control)

## Three ways to work

Choose a mode in the list above the message field. You see who does what and can change any agent.

- **With review.** One agent does the task, another reviews it, the first one fixes the findings. No copying answers by hand.
- **Team.** A lead splits a big task into parts, workers do them at the same time in copies of the project, a reviewer checks everything together. You approve the plan and decide when the changes move to the project. The lead can also choose the workers: then the team works in rounds until a check confirms the goal.
- **Autopilot.** Write a goal, for example “All tests pass”. The agent works towards it step by step until it gets there or reaches the time or step limit.

![A team at work: Claude split the task, Codex and DeepSeek are doing their parts](docs/screenshots/team-en.png)

All three work with Claude, Codex and models connected through an API. [How to use the modes](docs/en/USER-GUIDE.md#three-modes-with-review-team-autopilot)

## What else you can do

- **See the agent's plan.** What Claude Code or Codex has finished, what it is doing now and what comes next. The plan stays in the chat after the answer.
- **Add details while an agent works.** Claude and Codex read a message right after the current action, without stopping.
- **Keep two chats side by side** to run two tasks in one window.
- **Switch accounts by limit.** Press **Ctrl+Shift+U**. Codex and Claude Code have separate profiles and thresholds. For example, keep 20% of the 5-hour limit and 10% of the weekly one on your main account.
- **Check what Codex receives.** Open **+ → What Codex receives** before sending. Smart mode leaves out repeated instructions.
- **Connect local models** from LM Studio, Ollama or any OpenAI-compatible server.

![Mecode with an agent plan next to the chat](docs/screenshots/plan-en.png)

## First launch

1. Download **[Mecode_0.15.10_x64-setup.exe](https://github.com/Durruz/mecode/releases/download/v0.15.10/Mecode_0.15.10_x64-setup.exe)** and run it. The **Source code** archive is not an installer. Installing WebView2 may need the internet.
2. The wizard starts with the language. It installs the programs you are missing, including Claude Code and Codex, and helps you sign in. You can skip any step. If you are updating, back up important data and close Mecode first.
3. Choose a project folder, create a chat and pick a recipient. Subscriptions and API keys are not included.

> A first request for an agent in “Read only” mode: “Explain the structure of this project, find the entry point and tell me how to run it. Do not change files.”

<details>
<summary>Check the installer in PowerShell</summary>

For in-app updates Mecode verifies the Tauri signature itself. When you install manually, Windows may warn about an unknown publisher because the EXE has no Authenticode signature. Run this in the download folder:

```powershell
Get-FileHash .\Mecode_0.15.10_x64-setup.exe -Algorithm SHA256
```

Compare the `Hash` line with the [SHA-256 from the release](https://github.com/Durruz/mecode/releases/download/v0.15.10/Mecode_0.15.10_x64-setup.exe.sha256). If they differ, do not run the file.
</details>

**Updating.** From 0.10.1 on, click the version number next to settings, then **Check for updates** and **Update**. With 0.10.0 and older, finish your tasks, close Mecode and run the new installer over the current version. [Update settings](docs/en/SETTINGS.md#mecode-updates)

## Connect an agent

| Agent | What you need | Where to set it up |
| --- | --- | --- |
| [Codex](https://developers.openai.com/codex/cli/) and [Claude Code](https://code.claude.com/docs/en/overview) | The CLI and a sign-in. The wizard does both | **Providers** → `@codex` or `@claude` |
| [FreeHand](docs/FREEHAND.md) (RU) | The core is built in. Python 3.10+, Git Bash and a ChatGPT or API sign-in. WSL is not needed | **Experimental features** → add the `@freehand` profile |
| External ACP agent | An installed agent with Agent Client Protocol | **ACP agent** → command, arguments, name and MCP |
| Claude Code with your own API | The URL of an Anthropic Messages service and a key | **Model connections** → **Add** → **Anthropic Messages** |
| OpenAI-compatible API | A Chat Completions base URL, a model and a key if needed | **Model connections** → **Add** → **OpenAI Chat Completions** |

**FreeHand runs commands without a sandbox.** It works only with full access, in projects you trust. Every local MCP server needs its own permission. External ACP processes run with your Windows user's rights.

## A team of agents

Ask one agent to add file search, a second to write the tests and a third to review the result. You approve the plan and decide when the changes go into the project.

1. Open the root of a Git project without uncommitted changes. In chat choose **Team → Assemble a team**.
2. Describe the goal and appoint a lead and workers. Check write access and click **Check and start**.
3. Look through the files the lead suggests and click **Continue**. Workers run in separate copies of the project. Tasks that share files run one after the other.
4. If the reviewer finds a mistake, click **+ Before review** and add a task. After approval choose **View changes → Apply to project**.

## Working on a project

- **Conversation.** Edit a request in a new branch, pin models and come back to drafts.
- **Files.** Drag them into the chat from File Explorer. Files of up to 100 MiB are copied. Folders and larger files are passed by path, and the agent works with the originals.
- **Memory.** Save a decision below a message, build a project map and check which notes go into the next request.
- **Review.** Look at Git changes, start a local server, leave comments and request changes in the right panel.
- **Commands.** Click `>_` in an agent's card to see its commands, output and errors. **My terminal** is for your own.
- **Appearance.** Clay is the default design. There are also Mecode, Orbit, Studio, Paper, Focus and Terminal.

![Mecode settings](docs/screenshots/settings-en.png)

Chats and settings are stored on your computer in `%APPDATA%\mecode`. When you message an agent, your request and the selected context may be sent to its provider. Do not publish your profile, keys or backups with private data.

## Building from source

You need [Rust](https://rustup.rs). On Windows you also need MSVC Build Tools, the Windows SDK and WebView2.

```sh
# Desktop app (Tauri)
cargo run --manifest-path desktop/Cargo.toml

# Or the core with a simple browser page
cargo run -p mecode-server
```

To build the Windows installer, with Node.js and npm, from the repository root:

```powershell
.\build-windows.ps1
```

For a separate profile use `--data-dir`, for example `mecode.exe --data-dir D:\Mecode-Test`.

| Folder | What is inside |
|---|---|
| `crates/mecode-core` | Chat orchestrator, running agents, parsing `@mentions`, storage |
| `crates/mecode-server` | HTTP and WebSocket API (127.0.0.1 only), the `mecode` binary |
| `desktop` | Tauri app and interface |

### Tests

[GitHub Actions](https://github.com/Durruz/mecode/actions/workflows/tests.yml) checks the interface on Node.js 24, the core, server and app on Windows, and runs Clippy. No agent account is needed.

```powershell
node --test "desktop/tests-js/*.test.js"
cargo test --workspace --locked -- --skip claude --skip anthropic
cargo test --manifest-path desktop/Cargo.toml --locked -- --skip claude --skip anthropic
```

## Documentation

In English: [user guide](docs/en/USER-GUIDE.md), [settings](docs/en/SETTINGS.md).

In Russian for now: [architecture](docs/ARCHITECTURE.md), [API](docs/API.md), [roadmap](docs/ROADMAP.md), [configs](docs/CONFIGS.md), [plugins](docs/PLUGINS.md), [building the installer](docs/WINDOWS-RELEASE.md), [FreeHand](docs/FREEHAND.md).

## License

Mecode is distributed under the [MIT license](LICENSE). Third-party parts have their own licenses: the FreeHand port is under [Microsoft's MIT license](desktop/freehand/LICENSE), see the [notices](desktop/freehand/THIRD_PARTY_NOTICES.md).

Mecode is an independent project. It is not affiliated with Anthropic or OpenAI. Claude and Claude Code are trademarks of Anthropic, Codex and ChatGPT are trademarks of OpenAI.
