# Mecode settings

[Русский](../SETTINGS.md) · **English** · [User guide](USER-GUIDE.md) · [README](../../README.en.md)

> The English interface needs Mecode 0.14.0 or newer. Links marked “RU” lead to pages in Russian.

Open **Settings** at the bottom of the left panel. **Ctrl+F** starts the search, **Enter** opens the first result. In a narrow window the sections are in a drop-down list. Click the version to open **Updates**. You change the options of a single chat in the message field and the chat menu. For agents the order is: the defaults for new chats, then the chat's own settings, then the project's limit and plan mode.

| Section | What it sets |
| --- | --- |
| General | Window language, recipient in a new chat, how many times agents can reply to each other, resuming after a restart, what Enter does during a turn, how chats are shown |
| Setup wizard | Check of required programs, design, installing and updating tools through WinGet, optional browser MCP servers |
| Configs | Export and import of the interface, shortcuts, general settings and provider profiles, with a preview, new paths and commands, and rollback. [Details](../CONFIGS.md) (RU) |
| Appearance | Color mode, palette, text size, panels and other display options |
| Appearance and panels | A separate appearance config: themes, fonts, sizes, animations, panels and custom buttons. [Schema](../UI-CONFIG.md) (RU) |
| Keyboard | Shortcuts for history, panels, the message field and terminal, with a check for conflicts |
| Notifications | When to notify, permissions and a test notification |
| Updates | Updating Mecode, history, other versions, background checks and separate updates for Windows tools |
| Mecode help | Common questions with search and direct links to settings |
| Model connections | Local models and cloud APIs: OpenAI Chat Completions and Anthropic Messages |
| Accounts | Separate Codex and Claude Code subscription profiles, bars with the remaining quota, manual and automatic switching, going on after the limit resets |
| Agents | Claude Code profiles with their own API and models. The key is stored in Windows Credential Manager |
| Providers | Whether the CLI is installed, turning providers on and off, model, reasoning and access for new chats. **Choosing a model** sets what to take for simple, usual and hard tasks when **Choose for me** is selected |
| AI services | Automatic titles for new chats |
| Context optimization | How many tokens every Claude and Codex request takes and what can be left out: compaction, memory, subagents, skills, work profiles. [More](#context-optimization) |
| Codex provider | The kind of Windows sandbox |
| Claude Code provider | Claude in Chrome, quick replies, own MCP servers and command descriptions. **Quick replies** keep Claude Code open for 5 minutes after an answer |
| ACP agent | Named profiles, command and arguments, mentions, MCP servers for compatible agents |
| Provider limits | Subscription status, limit windows and refreshing the data |
| Provider restart | Retries when a CLI temporarily fails to start |
| Instructions for agents | Shared instructions for every turn. A folder's own instructions are set in its project |
| Questions for you | Whether an agent's answer options are shown as buttons |
| Projects | Adding, renaming and removing projects, their instructions, notes, extra folders and access mode |
| Files | File tree and preview of the working folder |
| Git | Repository details and actions for the active project |
| Pull requests | Status of the linked PR through `gh` |
| Memory | Library of saved notes. Automatic selection uses the project's notes |
| Workflows | Templates of step-by-step workflows and run history |
| Automations | Scheduled prompts, days and time, manual start and missed runs |
| AI plugins | MCP servers for Claude Code, Codex, ACP and FreeHand |
| AI skills | Instructions in the SKILL.md format |
| Mecode plugins | Installed packages and the catalog: templates, panels, commands and optional isolated code. [Format](../PLUGINS.md) (RU) |
| Environment variables | Variables for all projects and for single folders. Values are hidden in the interface but saved in the local config, so keep backups private |
| Browser | Rewriting localhost links and opening pages in the chat panel or system browser |
| Computers | Local HTTPS server, network, QR code, browser permissions, diagnostics and keeping the computer awake |
| Phone | The same window in a phone browser, at home and over mobile internet: address, QR code, Telegram bot, connected phones, your own domain. Below it is the address of a separate Mecode server. [How to connect](PHONE.md) |
| Computer control | The agent-desktop program, mouse and keyboard, programs allowed without asking. [What is always off limits](USER-GUIDE.md#computer-control) |
| Parallel work | How many agents can work at the same time. The rest wait in the queue |
| Storage and cleanup | When to archive chats and when to delete archived ones. Turn deletion off to keep the history forever |
| Experimental features | [Microsoft FreeHand](../FREEHAND.md) (RU): check, sign-in, models and turning the agent on. Shortcut: `Ctrl+Alt+9` |
| Community | Feedback on GitHub |

## Mecode updates

Click the version number at the bottom of the chat panel or in the settings header. The background check runs every six hours for the main profile and is off when you start Mecode with `--data-dir`. You can check yourself at any time.

- **Update** downloads the signed release for Windows x64. You can cancel the download. If the package is damaged or the signature is for another version, the installation does not start.
- **Remind me in an hour** hides the offer for a while. **Skip this version** works until the next release. To see a skipped update click **Check for updates**.
- **Install when tasks finish** waits until the agents and the queue are free. Close open terminals, the running preview and local services, save files and deal with unsent attachments. **Later** keeps the downloaded package until you quit Mecode.
- **Other versions** shows releases on GitHub. Pre-releases open separately. Old unsigned versions must be installed manually. Before going back to an older signed version, Mecode asks you to confirm and saves a copy of your data to `update-backups` inside the profile. CLI sign-in folders, WebView data and earlier archives are not copied. These copies hold personal data, so keep them on your computer.
- Under **Settings → Updates** you can turn off the background check and see the last 12 successful updates. If an update did not finish, start Mecode and check again or open the [releases page](https://github.com/Durruz/mecode/releases).

## Codex and Claude Code accounts

Open **Settings → Accounts** or press **Ctrl+Shift+U**. To switch quickly, click the profile name in the limits card. Codex and Claude Code accounts are managed separately.

1. Choose a provider, click **Add account**, give it a name and finish the CLI sign-in in your browser. Mecode does not limit the number of profiles. **Main** uses the CLI's standard sign-in.
2. To switch manually, click a profile. The shared choice applies to all chats without a pinned account. For one chat use the **Account of this chat** field. Running and queued tasks must finish first.
3. Open **Thresholds** for an account. **Keep 20% and 10%** keeps that much in reserve for 5 hours and for the week. You can enter other values from 0 to 100. Other profiles start with both thresholds at 0%. To leave an account out of automatic selection, clear its checkbox.
4. Turn on **Auto-switching** for the provider. It is off by default. In this example, when 20% of the 5-hour limit **or** 10% of the weekly limit is left, Mecode pauses new messages from this account and checks the others.

**Refresh all** checks the limits of every account, **⋯ → Refresh limits** checks one. Change the order by dragging or with ↑ and ↓ on the account number. **Who to choose first** sets whether accounts are tried by list order or by remainder. In the second case Mecode starts with the largest known reserve above the thresholds. Only fresh, confirmed limits count. If no profile fits, the check repeats in two minutes. For Claude Code, checking limits sends a short Haiku request that uses part of the quota.

Thresholds are checked after the CLI reports its data, so a request that has already started can use part of the reserve. Switching accounts keeps the Mecode chat and draft. The new profile starts its own CLI session, so Mecode gives the agent the task, the plan, the list of changed files and the last messages, and it goes on from the same place.

**Continue when the limit resets** helps when no other account is free. The chat shows when it will go on, waits and takes up the work itself. You can cancel the wait in the **Limit reached** card. Mecode must stay open.

Extra profiles keep their data in `cli-accounts` inside the Mecode folder. Do not publish it.

When you add a Codex profile or change the system sign-in, Mecode opens your default browser and copies the sign-in link. Until you finish, **Open in browser** and **Copy link** stay available in the accounts section.

**Change sign-in** in the row of the system Codex account can affect other programs that use the same CLI. **Delete** is available for the profiles you added. It removes the profile's data from Mecode, including its CLI folder and daily statistics. Chats stay, and pins to this account are removed.

## Reasoning, fast mode and Persistent

Open the model list below the message field. The slider changes the reasoning level, and the far left position is **Auto**. Arrow keys, Home and End work too.

- **Fast mode** (the lightning) is turned on for a chat with the button next to the model name or in the list. Models that support it are marked ⚡. If support is not confirmed, the button is hidden. Fast mode uses more of the limit or is billed separately. For Codex the shared setting **Allow Codex fast mode** applies too.
- **∞ Persistent** appears for GPT-6.3 Astra when your Codex profile reports this level. Click ∞ and send a task. Click again to return to the previous level for the next messages. **Stop** ends the current task. This mode can use more of the limit.
- **Autopilot** in the mode list is not the ∞ level: Mecode runs its steps, and it works with any model. [How to use it](USER-GUIDE.md#autopilot)

## Context optimization

Every message to an agent goes out together with the CLI instructions, the list of tools, the skills and the whole earlier conversation. The less of it there is, the slower your limit runs down. Everything that affects this is under **Settings → Context optimization**.

1. Click **Measure** next to Claude Code or Codex. Mecode asks the same short question three times with default settings and three times with yours, and shows the request size in tokens as reported by the provider.
2. Choose a **work profile** or change settings one by one.
3. Measure again.

| Setting | Measured on December 31, 2026 |
|---|---|
| **Short skill list** (Claude) | Request 28.9K → 24.0K tokens. Claude picked the right skill in all three tries |
| **Subagent model** (Claude) | The same task with a Haiku subagent instead of Sonnet cost 2.3 times less, with an equally complete answer |
| **Turn off subagents** | Claude: 2.6K tokens less per request, Codex: 1.4K less. The agent does all the work itself |
| **Turn off memory** | Claude: 900 tokens less. Codex memory is off, turning it on adds 1.3K |
| **Turn off 1M context** | A 200K-token window instead of a million, 4.9K tokens less per request |
| **Compact Claude Code context** | At 600K tokens by default. A lower threshold makes long conversations cheaper, but a summary replaces old messages sooner |

The numbers depend on your skills, MCP servers and CLI version, which is why you can measure on your own computer.

**Project instructions.** The section shows how much CLAUDE.md and AGENTS.md of the open chat's folder take. These files go out with every request: 15,000 characters are about 6K tokens for Claude. Mecode warns about long ones.

**Saved by Mecode.** The table counts the tokens that were not sent again today, in 7 and in 30 days: the agent gets instructions and notes once, and long replies from other agents come as excerpts.

### Codex request mode

The choice is saved right away and applies to the next Codex requests in all chats.

| Mode | What Codex receives |
|---|---|
| Smart (default) | Rules at the start of the session, then only changes to global instructions and project memory. In a one-to-one chat the next request may contain only your text |
| Standard | The earlier shared chat format. When you return from another mode, Mecode sends the initial rules once more |
| Clean | As little service text as possible in a one-to-one chat. Your instructions, files and plan limits stay. Question buttons and image generation may not appear. For a session without the earlier rules open a new chat |

After an account change, clearing or compaction Mecode sends the rules again. It does the same after an error or when it does not know the state of an old chat.

**Replies from other agents** limits how many characters of other agents' replies an agent gets per turn. The default is 4,000 for all replies together. A long reply is sent as an excerpt, and Claude and Codex can open the full text in the chat attachments. In “Do and review”, code that is already in the changed files is left out of the quote. Your messages are never shortened. **Full text** turns the limit off.

Claude Code gets the rules at the start of a conversation and then only what changed: rules, project instructions and notes, global instructions. After compaction everything is sent once more.

Type a message and click **+ → What Codex receives** to see the text Mecode has prepared for the draft. Viewing does not send the message or upload files. Codex's internal instructions and CLI history are not shown.

What we measured and did not add because it gave nothing: cutting long test output (both agents already read only what they need), custom compaction instructions (Claude remembered the early decisions without them), a separate Codex compaction threshold, and turning MCP servers off per chat (a server with 25 tools adds 290 tokens to a Sonnet request and none to a Codex one).

## Working folder and connecting agents

- **Projects** shows saved projects and the folders of open chats. **To projects** registers a folder without copying files. Removing it from the list does not delete files or conversations.
- In **Files**, **Git**, **Pull requests** and **Memory** you choose the working folder separately from the active chat. Checking a PR needs Git, GitHub CLI (`gh`), a sign-in through `gh auth login` and a branch of a GitHub repository.
- For environment variables check the scope before saving: a shared variable is available to all projects.
- In **Providers** choose a model for new chats from the catalog or enter an ID. For an external ACP agent put each argument on its own line.
- **Provider limits** shows quotas separately from token usage. A forced refresh asks the providers and can use part of the Claude quota.
- Shared instructions are limited to 16 KiB of UTF-8 text.
