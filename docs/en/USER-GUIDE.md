# Mecode user guide

[Русский](../USER-GUIDE.md) · **English** · [Settings](SETTINGS.md) · [README](../../README.en.md)

Mecode is the same on Windows and Linux; what is different on Linux is described [separately](../LINUX.md) (RU). The same window also opens [on a phone](PHONE.md).

> The English interface needs Mecode 0.14.0 or newer. Links marked “RU” lead to pages in Russian.

## Installation and first launch

1. Run the Mecode installer from [Releases](https://github.com/Durruz/mecode/releases/latest) or from a local build. It installs the app for the current user. If WebView2 is missing, the installer may need the internet. For Linux take the AppImage from the same page: [how to start it](../LINUX.md) (RU).
2. On the first launch a wizard opens. Start by choosing the window language. On the **Basics** step the wizard checks WebView2, Git with Git Bash, Node.js, Python and uv. If something is missing, click **Install missing**. Windows may ask for permission. You do not need to restart Mecode afterwards.
3. On the next steps choose a design, other programs and browser extensions. You can skip any step. The wizard is always available under **Settings → Setup wizard**.
4. The **Agents** step installs Claude Code and Codex and opens the sign-in page in your browser. One agent is enough to start. If you already have the Codex app, you do not need to install Codex separately. Instead of these two you can use [FreeHand](../FREEHAND.md) (RU). It is built in but needs Python 3.10+, Git Bash, its own sign-in and full access without a sandbox.
5. Choose a working folder above the message field. Below the field there are ready-made first tasks, such as **Tell me what is in this folder**: the agent only reads files and changes nothing. Then write your own.

If an agent does not answer, the error message names the reason and offers a next step: install the program, sign in, retry or continue with another agent.

## Updating Mecode

Click the version number at the bottom of the chat panel, then **Check for updates** and **Update**. Mecode verifies the signature, saves your text drafts and restarts. If a task is running, you can postpone the installation. In-app updates work from version 0.10.1. [All update options](SETTINGS.md#mecode-updates)

## Accounts, models and a second chat

1. Press **Ctrl+Shift+U** or open **Settings → Accounts**. The bars show how much is left for 5 hours and for the week. There you also add an account, set thresholds and turn on **Auto-switching**. Each provider switches on its own.
2. Choose a model and reasoning level below the message field. If you would rather not choose, take **Choose for me**: [how it works](#model-reasoning-access-and-limits). The lightning button turns on fast mode. The ∞ button for GPT-6.3 Astra turns on Persistent. If your profile has not confirmed support for a mode, its button is hidden.
3. To preview a request, choose Codex and click **+ → What Codex receives**. You can change how instructions are sent under **Settings → Context optimization**, which also shows how many tokens every request takes.
4. Click **Open a second chat** or **Create a chat side by side**. At the top of the second panel you can choose another conversation.

**When the limit runs out.** With auto-switching, Mecode takes another account that has quota left. The new account cannot see the old session, so the agent gets the task, the plan, the list of changed files and the last messages and goes on from the same place. If there is no other account, click **Continue** in the **Limit reached** card after the limit resets. To let the chat take up the work itself, turn on **Continue when the limit resets**.

[How thresholds and session changes work](SETTINGS.md#codex-and-claude-code-accounts)

## Finding a setting

There are three buttons in the top right corner. **Project** opens a menu with every action: folder, website and GitHub, files, changes, tasks, browser, second chat, panels, usage and local services. Start typing to find one, and use the pin button to keep up to two favorites next to it. The bell shows notifications, **⋯** holds the actions of this chat. To bring back separate buttons, turn off **Settings → Appearance → One row of buttons**.

You change the theme under **Settings → Appearance**: the first click selects it, the next one switches between light and dark. **New Year decorations** are there too, with snow, a snowdrift on the message field and a snowman. You can roll the snow into a ball with the mouse and throw it, or click the pixel Claude on the start screen.

Click **Settings** at the bottom left. **Ctrl+F** jumps to the section search: type `FreeHand` or `MCP` and press Enter. In a narrow window use the drop-down list. **Mecode help** has its own search over 12 answers with links to the settings. [All sections](SETTINGS.md)

## Shtab

The **Shtab** tile in the left sidebar opens Shtab in place of the chat: three rooms, Mecode chats, Dot and Claude Duet. Its badge shows how many agents are waiting for an answer. Closing keeps the draft, scroll position and selected chat.

Add as many Dots and Duets as you need, each with its own sign-in. Select an agent to open its card: chat, prompt, connections and tasks. In the main window, the Dot or Duet site opens inside Shtab.

Write a task once under **What needs doing?** and choose one or more agents. Memory, files and the calendar are shared. You approve events and memory lines suggested by agents.

Select Dot or Claude Duet. In the main window, **Open site** shows the agent in place of the chat. **In browser** opens the site in your browser. If you have a draft, choose **Copy draft** to paste it on the site. Your chat and project files are never sent automatically. Embedded agents stay open in the background when you return to your chat.

**Open in separate window** moves the screen to the second window while chats stay in the main one. **Return to main window** closes the second window and brings the screen back to the main one. Choosing a chat, Dot or Claude Duet in the second window opens it in the main window. Closing the main window closes the second one too; a separate window never reopens by itself after a restart.

## Working with several agents

Click **Remember** below a message and keep only the part you need, without secrets. Under **+ → Memory and project map** you can pin a note, see which notes match the draft and save a map of the working folder. When you hand a task to another agent, send the history or edit the summary.

Data is stored in `%APPDATA%\mecode`. To open a separate profile run `mecode.exe --data-dir D:\Mecode-Test`. One data folder supports one running copy of Mecode. When you investigate a problem, use a separate profile so that tests do not mix with your chats.

## Projects, history and chat

| Feature | How to use it | What is saved |
| --- | --- | --- |
| Projects | Add an existing folder from the sidebar or the project settings. In the project editor set instructions, notes and extra folders | Registered projects and their context by folder |
| History and archive | Open **Archive** or search the list. Chat search filters the list, message search opens the message it found | The archive keeps the chat and its history. Automatic archiving and deletion have separate terms |
| Start screen | Open an empty chat. **Overview**, **Models** and **Limits** show statistics and provider data for 7, 30 or 90 days | Statistics come from the app's own data. A new profile shows zeros |
| Recipients | Choose a recipient above the message field, or write `@codex`, `@claude`, `@acp`, an ACP profile's mention or `@all`. Who a new chat writes to is set under **Settings → General → Recipient in a new chat** | Each agent has its own session. The agent you mention gets the new messages with their authors |
| Attachments | Drag files and folders from File Explorer or click **+**. Files of up to 100 MiB are copied when you send the message. Folders and larger files are attached **by path**, without copying. **×** removes an attachment from the draft | An attachment by path gives the agent the location of the original. Access depends on permissions. If the original is moved or deleted, the link stops working |
| Controlling a turn | Enter puts a new message in the queue. **Send now** or Ctrl+Enter delivers it right away: Claude and Codex read it without stopping, any other agent stops and starts with it. Use the stop button to end the active turn | After you stop a turn, edits already made stay on disk |
| Side question | In Claude's card click **Ask on the side**, type a question and press Enter. Your draft is kept. You can also write `/btw what is the plan?` | The main work goes on. The side request uses a copy of the conversation and counts towards the model's limit. The answer appears only in the card and is not saved |
| Branches and handoff | Create a branch from a message to continue with a copy of the history up to that point. A handoff creates a separate chat with a summary | The new branch has its own sessions. A Git branch and the chat history are independent |

Each agent has its own limit and context. To work in parallel, set how many agents can run at the same time. If agents address each other, **Agents replying to each other** under **Settings → General** stops an endless exchange.

### Three modes: With review, Team, Autopilot

Choose a mode in the list above the message field, next to the folder name. In a canvas card it is in the title bar, next to the recipient. The message field shows who does what. Click an agent's card to change the agent, its model or access.

Every chat has its own mode: the agents and limits of one chat do not change because of another, and they are kept after a restart. A new chat starts with what you chose last.

| Mode | When to use it | How it works |
| --- | --- | --- |
| **With review** | A change that has to be right | One agent does it, another reviews it, the first one fixes the findings |
| **Team** | A big task with independent parts | A lead splits the task, workers do the parts at the same time, a reviewer checks them together |
| **Autopilot** | A clear goal with many steps | One agent decides what to do next until it reaches the goal or the limit |

All three work with Claude, Codex and models connected through an API, such as DeepSeek. Such a model needs access to files. If it has none, an **Allow edits** button appears next to the warning.

While a mode is working, a card above the message field shows who is doing what and how much has been spent, with **Pause** and **Stop**. The same card appears in a second chat and on the canvas. A chat that waits for your decision has a question mark in the list. The result stays in the chat.

### Do and review

Choose **With review** and send a task. The default is two reviews, which means at most four answers. The mode stays on for your next messages.

- **The reviewer** does not change files. Claude, Codex and API models can review. The reviewer can still run commands you have allowed in Claude Code's own settings.
- **If the agent asks you something**, the work waits. Reply and it goes on by itself.
- **Your message** during the work joins the current turn. **Stop** stops both agents.
- **The result** shows what was fixed, what is left, where the agents disagreed and which files changed. If the reviewer did not open the files, the result says so. **Fix the rest** starts another round.

### Team

Choose **Team** and describe a big task.

1. The lead opens the project and splits the task into parts. It does not change files.
2. Read the plan. **Edit** lets you change any part. Work starts when you click **Start work**.
3. The workers do the parts at the same time, each in its own copy of the project. If two of them changed the same place, the second one redoes its part on top of the other's changes.
4. The reviewer looks at everything together. The workers fix the findings themselves, up to two times.
5. Click **View changes**, then **Move to the project**. Your files do not change before that. **Undo the move** takes the changes back.

The folder can be without Git or have unfinished changes: the team starts from what is there. Git only has to be installed. Files with keys and passwords, such as `.env`, are not copied unless you added them to Git yourself.

**Details** on the card opens the tasks, reports, changes and the chat of every member. You can also stop one of them there. The chat stays free while the team works, so you can write about something else. The default limit is 16 replies for the whole team.

#### A team that works until the goal

You do not have to split the work yourself. In the list of workers choose **The lead chooses the workers** and write the result you need.

1. The lead looks at the project, picks workers for the task and suggests a model for each. You see the plan before the work starts.
2. The workers do their parts. Then Mecode runs your check command, and the reviewer decides whether the goal is reached.
3. If it is not, the lead hands out fixes and the round repeats.

In the team settings you can set:

- **Check with a command**, for example `npm test`. While the command fails, the goal does not count as reached, whatever the agents say.
- **The goal is reached when**: a condition for the reviewer, for example “all tests pass”.
- **How many times the work can be fixed and checked again**: the limit of rounds. When they run out, you decide: **One more round** or finish.

**Show on the canvas** places the windows of the whole team below this chat. You can see who is doing what and look into every window.

### Autopilot

Choose **Autopilot** and write the result you need, for example “All tests pass”. The agent takes a step, checks it and moves on to the next one.

- **The limit** is 2 hours and 50 steps by default. You can limit tokens too. When the limit is reached, the work stops, and a button on the card gives the same amount again.
- **Access.** With **Allow edits** Claude does not run commands, so it cannot run the tests itself. **Allow commands** switches it to **Auto-review**.
- **You can write to the agent** at any time. It takes your message into account and goes on. If the agent asks you something, the work waits for your reply.
- **Next goals** go into a queue. The agent takes them up when the first one is done.
- **After a network or server failure** the agent tries again in 10 seconds, then in a minute. A third failure in a row pauses the work.
- **“Goal reached”** is the agent's own conclusion. The result says how it was checked and what was done at every step.

Autopilot is not the ∞ Persistent level in Codex. Mecode runs the steps, so the mode is the same for every model.

## Model, reasoning, access and limits

- **Model and reasoning.** Click the model name at the bottom of the message field and choose a provider and model. The scale shows the levels the model offers. **Fast mode** appears only if the model supports it. It uses your limit faster, and for Claude it may be billed separately.
- **Choose for me.** This item is in the model list. A simple task gets a fast model, a hard one gets a strong model. The line above the answer says what was chosen and why. The choice is made once per chat, because changing the model in the middle of a conversation costs more. If the answer did not work out, Mecode offers a stronger model but never takes it without your consent. Set the models for simple, usual and hard tasks under **Settings → Providers → Choosing a model**.
- **Access.** **Read only** blocks writing with the provider's sandbox, if it has one. **Allow edits** permits writing in the working folder. **Auto-review** and **Full access** depend on the provider. A project can restrict a chat's mode, and **Plan** switches to reading. An external ACP process runs with your Windows user's rights, so connect only agents you trust.
- **Limits.** In the limits panel you can switch providers and refresh the data. An update error applies only to the provider it names, and the last data received stays on screen. If there is a problem, check the CLI sign-in, the subscription and the restrictions of the model you chose.
- **ACP.** Under **Settings → ACP agent** set a name, mention, program and arguments. Give two profiles different mentions. If you need tools, add an MCP server and check that the agent supports it.
- **Streaming Codex answers.** Mecode shows the first words as soon as they arrive. If your settings, extra launch arguments or project variables are not compatible with this mode, Mecode uses `codex exec`, and the text may appear only when the answer is finished.

## Context, memory and diagnostics

Click the percentage or token count next to the message field. The **Context** menu shows how full the window is and lets you compact it.

For Claude you see what takes up space: messages, MCP tools, system tools and prompt, skills and `CLAUDE.md`. Below are the auto-compact buffer, free space and tools loaded on demand, which take space only when needed. Claude Code calculates this without a request to the model. The menu refreshes itself during an answer, after it and after compaction.

You choose the threshold in the same menu, in the **Auto-compact at** row. It applies to all Claude chats from the next message. **Compact now** compacts right away.

For Codex the menu shows the tokens of the last call: cached and new input, reasoning, the answer and commands. Expand **What Mecode sent** for an estimate by section. It covers only text and paths prepared by Mecode. Codex adds its own history, file contents and tools. One request can call the model several times, and the total is in the token usage report. For subscription limits see **Accounts**.

1. **Instructions and notes.** Set shared instructions in settings and project instructions in the project editor. Notes that match the request go into the turn within a budget.
2. **Compaction.** Open **Compact context (summary)** in the chat menu, check the summary and confirm. The history stays in the chat, and new sessions start from the summary.
3. **Token usage.** The report in the chat menu has an estimate per turn and compares averages before and after compaction. Estimates differ from the provider's numbers.
4. **Run log.** It shows the agent, time, status and error of every turn. You can retry a failed, canceled or interrupted turn. If the turn could change files, look at the Git diff first to see what was already done.
5. **Restart.** Under **Settings → General** you can turn on **Resume interrupted chats after a restart**.

## Workspace views

Choose **Chat**, **Files**, **Changes** or **Canvas** at the top. In a narrow window click the current view's icon with the arrow. You can change the shortcuts in settings.

| View | What you can do |
|---|---|
| **Chat** · Alt+1 | Go back to the conversation and the draft |
| **Files** · Alt+2 | Find a file in the current folder and view it next to the chat. A file link in the conversation opens here too |
| **Changes** · Alt+3 | See how the last run went: whether the tests passed, how many commands and errors there were, how long it took. Below are the files with their differences and the **Viewed** mark, your comments and your decision. [Reviewing an agent's work](#reviewing-an-agents-work) |
| **Canvas** · Alt+4 | Keep several chats, notes and sites on one surface. [More](#chat-canvas) |

In **Files** and **Changes** the **Expand** button gives the file the whole width of the window. The cross returns you to the chat. **Project → Focus** collapses the side panels, choosing it again restores the layout.

Comments are kept separately for each chat and stay after a restart.

### Reviewing an agent's work

1. Open **Changes** (Alt+3). The line at the top says whether the last run succeeded and which tests ran. **Plan** unfolds the steps the agent promised.
2. Go through the files and mark them **Viewed**.
3. Point at a line and click **+** to comment on that line. You can also comment on a file, on a plan step or on the work as a whole.
4. **Request changes** sends all comments to the agent that made the edits, in one message. **Accept** marks that you are happy with the result. Nothing goes to Git until you click **Commit…**.

## Chat canvas

The canvas is a surface where chats, notes and sites lie side by side. Open it with **Canvas** at the top or Alt+4. The first time, your recent chats are already there.

Use it when several chats work on one task. For example, Claude writes the code, Codex reviews it, and the project site is open next to them:

1. **Put chats side by side.** The **Chat** button below creates a new one, or drag an existing chat from the list on the left. A chat card is a real chat: you can type, attach files, change the agent, model, reasoning level and access, and stop a reply.
2. **Connect them with a wire.** Drag from the dot on any side of the first card to the second chat.
3. **Write to the second chat.** Its agent gets your message and the latest reply from the first one.
4. **Ask everyone at once.** Hold Shift, drag around the cards and click **Discuss together**.

The **?** button at the bottom of the canvas shows the same with a picture.

| What to do | How |
|---|---|
| Move the canvas | Drag an empty spot. Over cards: the middle mouse button, or hold Space and drag. |
| Zoom | Mouse wheel, Ctrl with the wheel, or a touchpad pinch. `0` returns to 100%, `1` shows all cards. |
| Scroll a chat | Click its card. Until a card is selected, the wheel zooms. |
| Expand a card | The button in its top right corner or a double-click on the title. The same button or Esc puts it back. Clicking another chat in the list opens it instead. |
| Add a card | The panel below or a double-click on an empty spot. You can drag a chat from the list on the left. |
| Select several | Shift and drag, or Shift-click titles. Ctrl+A selects all. |
| Arrange | The four squares button: grid, row, by project, by status. |
| Undo | Ctrl+Z on the canvas or the button below. |
| Remove from the canvas | Delete or the card menu. The chat itself stays in the list. |

**Wires.** Every side of a card has a dot: drag from it to another chat. With the next message, the agent gets the latest reply of the connected chat, the text of a note or the address of a site. What the agent has already seen is not sent again. The feed shows a “From the canvas: …” line. On its own, such a wire never starts anyone.

**How the line runs.** Move the mouse straight and the canvas lays the wire by itself, starting from the side you took. Lead it around other cards and it stays the way you drew it.

- To end at a certain side, release the mouse right at that edge: its dot lights up.
- Drag a finished line anywhere to bend it. Click it and choose **Straighten** to let the canvas run it again.
- To draw it differently, drag between the same cards once more. The wait and the task on the wire stay.

**Working in a chain.** Click the wire between two chats and turn on **Wait for the answer**. Now a message in the second chat waits until the first one finishes. Write a task in the field below, such as “Check this and fix the mistakes”, and the second chat starts by itself as soon as the first one answers. The task is shown above the wire.

- If several such wires lead to a chat, it starts when all its neighbours have answered.
- If several agents answer in the first chat, the second one waits for each of them.
- A mode hands the work over when all of it is done: **With review** after the last review, **Autopilot** at the goal, **Team** once you have moved its changes into the project. The neighbour gets the result: what was done, what the review showed and which files changed.
- If the second chat has a mode, the task on the wire starts it in that mode. **Team** makes a plan and waits for your approval.
- If the first chat fails, is stopped or asks you a question, the task goes no further.
- Chats cannot wait for each other in a loop: the canvas will not turn such a wire on.

**Discussion.** Select several cards and click **Discuss together**. A chat with all enabled agents opens, wired to every selected card.

**Run recording.** The button with this name at the bottom of the canvas shows how the work went along the wires or in a team: who worked when, what was passed on and how much it took. Drag the time bar or click **Watch**. **Where it broke** goes to the failure. **Repeat from here** starts the work again from the chosen step. Edits in files stay; undo them on the [changes card](#files-browser-git-and-terminal).

From far away, a card shows a summary: the agent, the title and what it is doing. **Chat** (Alt+1) closes the canvas and opens the chat selected on it.

## Files, browser, Git and terminal

- **The Project menu** at the top holds everything about the open folder: files, changes, Git and commit, the site and the GitHub repository. Mecode finds the site address itself or asks for it once.
- **Files.** In **Files** you can view code, images, PDF, audio, video and HTML. Source files are limited to 256 KiB. Local HTML opens without scripts. To run a web app choose **Site**.
- **3D models.** WebGL 2 is needed. GLB, glTF, OBJ and STL files of up to 32 MiB are supported. Embed textures and data into GLB and glTF files. Rotate with the mouse or arrow keys, zoom with the wheel or + and −, press Home to reset the view.
- **Links.** A link can open in the viewer panel. If the site does not allow embedding, click **In browser**.
- **Git.** Click **Commit…** in **Changes** or **Project → Git and commit**, choose a file and read the diff. You can switch or create a branch, commit selected files and push the branch. The status of a linked PR is available when `gh` is installed and signed in. Remote operations use your own Git credentials.
- **Worktree.** Creating a worktree links the chat to a separate Git working folder. Check the chat's current folder and unsaved files before switching.
- **Progress.** All agent messages stay in the feed in order, and the work between them is folded into one line: “Ran 8 commands, changed 2 files, 1 error”. Click it to see every step. While the agent works, one line above the message field says what it is doing and for how long. The arrow opens the steps, the agent terminal and **Ask on the side**.
- **A finished file** in a reply is shown as a card with an icon, name and size. Click it to open the file. Mecode asks before running a program. The card's **⋯** menu has **Show in folder**, **Copy path** and **Save as**.
- **Changes card.** Below an answer you see the files the agent created, changed and deleted, with line counts. Click a file to see the difference. **Undo** returns the files to what they were before this answer, **Restore** brings the edits back.
- **Agent plan.** For work with several steps Claude and Codex make a list themselves. It is visible in the turn card and stays in the chat after the answer. To be sure you get one, ask: “make a plan first”.
- **Agent terminal.** Click the line with the current action, then **Open agent terminal**. You see the commands the agent ran, their output and exit codes. Scroll up to stop automatic scrolling.
- **My terminal.** Switch to this tab for your own commands in the project folder. The shell runs with the rights of the user who started the app.

## Workspace

**Who is working now.** When an agent is busy or waits for an answer, a button like “Working 2, waiting for you 1” appears above the chat list. Click it to see the chat, who works there, what they are doing and for how long. Those waiting for you come first. **Open** takes you to the chat, **Stop** ends the work.

**Notifications** open with the bell or **Ctrl+Shift+J**: answers, checks and errors. You can keep only what waits for your reply. **Ctrl+Shift+F** searches the messages of all chats.

**Ctrl+Shift+K** opens the workspace. The sections are on the left:

| Section | What it holds |
|---|---|
| **Project** | File snapshots and going back to them, checks after every answer, commands the agents ran in this folder |
| **Open folders** | All folders with chats, a new chat in any of them |
| **System** | How much of the processor and memory Mecode and every program it started take, connections to the agents, the error log |

A snapshot keeps up to 400 files of the folder, except files with secrets. You can bring back one file or the whole snapshot.

## Computer control

An agent can work in programs for you: open a window, read what is in it, press a button, type text.

1. Install **agent-desktop** under **Settings → Computer control**. It is an open-source program of a few megabytes. Codex with the Codex app controls the computer itself and does not need it.
2. In a chat click **+ → Control the computer** and describe what to do.
3. When the agent wants to open a new program, Mecode asks you: **Allow**, **Always allow** or **Don't allow**.

While an agent is at the computer, a strip with a **Stop** button stays on top of the windows. One chat controls the computer at a time, the others wait. At first the agent works in the background and does not disturb you. If a program cannot do that, its window comes to the front when you pause. You can turn this off: **Use the mouse and keyboard**.

**Always off limits:** banks, payments and exchanges, password managers, administrator windows, Windows security, the command line, Mecode itself and other agents. Fields for passwords, codes and card numbers look empty to the agent. Text on the screen is information for it, not an order, so it should not follow requests from someone's site. Still, check what it does, especially in mail and shops.

## Mecode on a phone

The phone opens the same window: chats, the canvas, modes, changes and settings. Turn on **Settings → Phone**, point the camera at the QR code and add the page to the Home Screen. The computer must be on. A button in your own Telegram bot opens the same window, and the bot writes to you when an agent finishes. [Connecting, security and what to do if the address does not open](PHONE.md).

## Web search with sources

1. In an open chat click **··· → Web search with sources**, enter a query and start the search.
2. Tick up to five pages and write a question. You can open the originals.
3. Click **Insert into message**. Mecode extracts text from the pages and prepares a draft. Check it, choose a recipient and send.

The query goes to an external search service. Pages behind a sign-in, pages that need JavaScript and unavailable addresses may not open.

## Tools and automation

| Tool | Where to find it and how to use it |
| --- | --- |
| Prompts | Save a text and insert it into a draft later |
| Skills | Open the list of skills and choose one. The list comes from the Claude, Codex and project folders |
| Extensions | Install or turn on a package from the built-in catalog in settings. External JSON catalogs are supported |
| Workflows | Build a sequence of steps and run it for a project. The run history shows each step and lets you cancel. Every run has its own chat |
| Automations | Choose a chat, a text and an interval or days and time, and decide what to do with a missed run. The scheduler works while Mecode is running |
| Code Mode | Open it from the chat menu to read or search the project in bulk with Python. On Windows it runs in an AppContainer with read access to the project folder |

## Appearance, notifications and maintenance

- **Language.** Change it under **Settings → General → Interface language**. The window reloads, and chats and drafts stay. Agents answer in the language you write in.
- **Appearance.** Set the color mode, theme and text size under **Settings → Appearance**. Shortcuts are under **Keyboard**.
- **Notifications.** Choose when Mecode should notify you about a turn. Windows focus modes can hide notifications.
- **Backups.** Close Mecode and copy the data folder to a private place. Your Git working folders and CLI session data are stored separately. The configuration may contain environment variables, so do not attach a profile archive to a public issue.
- **CLI does not start.** Check its path and sign-in from a Windows terminal, open the run log and repeat the error in a separate profile. For a report give the Mecode version, provider, access mode, steps and error text, without tokens, secrets or paths to personal folders.

### How local links work

- Mecode does not load a folder or a large file when you attach it. The absolute path goes into the chat history and the request. Depending on its permissions, the agent can read and change the original.
- To see the path before sending, hover over the attachment. For folders there is also **+ → Attach folders by path**.
- An `.mchat` export includes copies of attachments, and replaces local links with a note that gives the name. The archive is limited to 160 MiB. If the app or an agent wrote a path or contents in a message, that text is saved as usual.

### Choosing models and sending attachments

- Click **☆** in the model menu to move a model to the top of the list. The choice is saved on this device for each agent profile.
- In the search you can type several words from the name or ID. **↑/↓** move, **Enter** selects.
- Above the draft you see the number of attachments, the size of copies and the number of local links. **Remove all** clears the attachments and keeps the text.
- During an upload **Cancel** stops the message from being sent. The text and attachments stay in the draft. This does not take back a message already sent and does not stop an agent.
