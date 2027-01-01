# Mecode API (контракт ядра для интерфейса)

Сервер: `cargo run -p mecode-server` → `http://127.0.0.1:7878` (порт в `%APPDATA%\mecode\config.json`).
Слушает только 127.0.0.1. Запросы с чужим `Origin` получают 403. Разрешены: тот же хост,
`tauri://localhost`, `http://tauri.localhost`, `https://tauri.localhost`.

**Ключ.** Каждый запрос к `127.0.0.1` передаёт ключ в заголовке `X-Mecode-Token`, иначе ответ 401. Ключ новый при каждом
запуске. Отдельный сервер печатает его в первой строке: `Mecode: http://127.0.0.1:7878/#token=<ключ>`. Без ключа доступны
только страница интерфейса, её значок и `/plugin-sandbox.html`. Там, где заголовок передать нельзя, ключ стоит в адресе:

- `/api/events?token=<ключ>` для WebSocket;
- `/api/rooms/{id}/file?path=…&token=<ключ файлов>` для картинок и страниц. Это отдельный ключ, он открывает только чтение файлов чата.

Для веб-чата за HTTPS-прокси задайте `--public-origin` и используйте WSS по публичному адресу. [Настройка прокси](SELF-HOST.md).

## Модель

```ts
type AcpProfileId = `acp-${string}`; // после acp- идёт UUID в каноническом формате
type AgentId = "claude" | "codex" | "acp" | AcpProfileId;
type Author  = "user" | AgentId | "system";
type Kind    = "chat" | "activity" | "error" | "clear";  // clear = граница контекста
type Target  = "all" | AgentId;

interface Message { seq: number; author: Author; kind: Kind; text: string; ts: string /* ISO */;
                    attachments?: Attachment[]; plan?: true }
interface Attachment { id: string; name: string; path: string; size: number; is_image: boolean }
interface SavedPrompt { id: string; title: string; text: string }
interface Room {
  id: string; title: string; workspace: string; created: string;
  default_target: Target;
  parent_id?: string; auto_title?: true; title_from_first_message?: true;
  workflow?: true; archived?: true; archived_at?: string; in_flight?: AgentId[];
  mode?: ChatMode;                              // выбранный режим, нет — обычный чат
  teams?: { run: string; ready?: true; asks?: true }[]; // запущенные отсюда команды без итога; ready — правки ждут переноса, asks — нужно решение человека
  handed?: string[];                            // задания с проводов доски: ждут, пока чат освободится
  undone?: number[];                            // ответы, правки которых человек отменил: seq карточки изменений
  auto?: Partial<Record<AgentId, AutoPick>>;    // модель, которую подобрал Mecode, и ступень выше
  resume?: { agent: AgentId; at: string };      // лимит кончился: когда чат продолжит сам
  seat?: string;                                // окно доски, в которое сел участник команды
  computer?: true;                              // агентам этого чата разрешено управлять программами
  agents: Partial<Record<AgentId, AgentSettings>>;
  context: Partial<Record<AgentId, ContextUsage>>;
  sessions: Partial<Record<AgentId, string>>;  // служебное
  cursors:  Partial<Record<AgentId, number>>;  // служебное
}
type ChatMode =
  | { kind: "pair"; doer: AgentId; reviewer: AgentId; max_rounds: number }
  | { kind: "team"; lead: AgentId; workers: AgentId[]; reviewer: AgentId; turns: number; tokens?: number;
      crew?: { rounds: number; check?: string; done_when?: string } }  // команда до цели: workers — кого может позвать главный
  | { kind: "autopilot"; agent: AgentId; minutes: number; steps: number; tokens?: number; queue?: string[] };
interface RoomView extends Room { busy: AgentId[]; queued: AgentId[] }
type Permission = "read" | "edits" | "auto" | "full";
interface AgentSettings { model: string /* "" = по умолчанию */; effort: string /* "" = по умолчанию */;
                          permission: Permission; fast: boolean /* только если ModelInfo.fast */ }
interface ContextUsage {
  used: number; window: number | null;
  // Последний вызов Codex. cached входит в input, reasoning входит в output.
  breakdown?: { input: number; cached: number | null; output: number; reasoning: number | null };
  // Символы сообщений, инструкций, проекта, путей, разметки и сводки Mecode.
  prompt_chars?: [number, number, number, number, number, number];
}

// Окно доски чатов. Чат занимает не больше одного окна, до 200 окон и 400 проводов.
interface Node { id: string; kind: "chat" | "note" | "site"; x: number; y: number; w: number; h: number;
                 room?: string; text?: string; url?: string;
                 color?: "red" | "amber" | "green" | "teal" | "blue" | "violet" | "pink" }
// Провод ведёт в чат. wait: чат to не начинает ход, пока from работает. task вместе с wait: to получает это задание сам, когда from ответил.
interface Wire { from: string; to: string; wait?: boolean; task?: string /* до 4000 символов */ }
type ShtabAgentKind = "chat" | "dot" | "duet";
type ShtabAgentStatus = "working" | "waiting" | "idle" | "stale" | "disconnected";
type ShtabTaskStatus = "queued" | "working" | "review" | "waiting" | "done";
interface ShtabAgent { id: string; kind: ShtabAgentKind; name: string; status: ShtabAgentStatus;
  room_id: string | null; project: string | null; line: string | null; question: string | null;
  error: string | null; last_opened_at: string | null; updated_at: string | null; run_id: string | null }
interface ShtabTask { id: string; title: string; status: ShtabTaskStatus;
  agent_id: string | null; updated_at: string }
interface ShtabEvent { id: string; agent_id: string; text: string; at: string }
interface ShtabSnapshot { version: 1; revision: number;
  agents: ShtabAgent[]; tasks: ShtabTask[]; events: ShtabEvent[] }
interface ModelInfo { id: string /* "" = по умолчанию */; name: string; description: string;
                      efforts: string[]; default_effort: string | null; is_default: boolean;
                      fast: boolean /* ускорение подтверждено активным CLI */;
                      fast_speed?: string /* например "1,5×", если CLI сообщил */; persistent: boolean }
// Чем занято окно Claude. id: messages, system_prompt, system_tools, mcp_tools, memory_files, skills, custom_agents.
interface ContextReport { used: number; window: number; compact_at?: number /* порог автосжатия CLI */;
                          parts: { id: string; name: string; tokens: number }[];
                          deferred: { id: string; name: string; tokens: number }[] /* загрузится по необходимости, места не занимает */;
                          lists: { id: string; items: { name: string; tokens: number }[] }[] /* состав mcp_tools, mcp_tools_deferred, skills, memory_files, custom_agents */ }
interface Limits { plan: string | null; account: string | null;
                   windows: { id: "5h" | "7d"; used_percent: number; resets_at: number | null /* unix сек */ }[];
                   updated_at: string }
```

### Что значат разрешения

| permission | Claude Code | Codex |
|---|---|---|
| `read` | `dontAsk` и запрет `Edit`, `Write`, `NotebookEdit`: читает и выполняет команды, разрешённые в настройках Claude Code, остальное молча отклоняется | песочница `read-only` |
| `edits` | `acceptEdits`: правки файлов в папке проекта принимаются, команды и файлы вне папки отклоняются. Песочницы ОС нет | песочница ОС `workspace-write`: запись только в папку проекта |
| `auto` | `auto`: решения принимает классификатор Claude Code, может выйти за папку | `workspace-write` + автопроверка запросов (`approvals_reviewer=auto_review`) |
| `full` | `bypassPermissions`: без ограничений | без песочницы и подтверждений |

Параметры сообщения `plan: true` и `read_only: true` устанавливают разрешение `read` на один ход: первый просит план, второй ничего не добавляет к тексту. Для Claude настройка `claude_sandbox` дополнительно включает песочницу Bash в режимах `edits` и `auto` на поддерживаемых платформах. ACP запускается с правами пользователя ОС. В режиме `read` клиент выбирает отказ, в остальных режимах предпочитает разовое разрешение, затем постоянное. Без подходящего варианта запрос отменяется.

## REST (JSON, `Content-Type: application/json`)

| Метод | Путь | Тело | Ответ |
|---|---|---|---|
| GET | `/api/health` | — | `{ok, claude: string\|null, codex: string\|null}` — версии CLI, `null` = не найден |
| GET | `/api/rooms` | — | `RoomView[]` (новые сверху) |
| POST | `/api/rooms` | `{title?, workspace?, quick?, reuse_empty?}` | `Room`. Для обычного чата укажите существующую папку. При `quick: true` пустой путь выбирает папку по умолчанию, а `reuse_empty` может содержать ID пустого чата для переиспользования |
| GET | `/api/rooms/{id}` | — | `RoomView` |
| PATCH | `/api/rooms/{id}` | `{title}` | `Room` — переименование |
| DELETE | `/api/rooms/{id}` | — | `{ok}` — удаляет чат и историю безвозвратно, агенты останавливаются. В UI спрашивать подтверждение |
| GET | `/api/rooms/{id}/messages` | — | `Message[]` |
| GET | `/api/rooms/{id}/history` | `focus?`, `before_clear?`, `compact?`, `streamed?` | До 120 сообщений в `rows`. Без `focus` приходит последняя страница. Для перехода передайте значение `previous` или `next` как `focus`. Флаг `before_clear=true` включает сообщения до очистки. При `compact=true` поле `events` ссылается на сообщения текущей страницы по `seq`, поля `plan` и `pending_plan` не заполняются. При `streamed=true` в ответе нет черновиков `previews` |
| GET | `/api/search/messages?q=…` | — | До 50 совпадений в репликах всех чатов, включая архивные, новые сверху. Поиск построчный, без учёта регистра. Запрос от 2 до 200 символов без пробелов по краям. Поля результата — `room_id, room_title, seq, author, ts, excerpt` |
| POST | `/api/rooms/{id}/messages` | `{text?, attachments?: string[], plan?: boolean, read_only?: boolean, steer?: boolean}` | `Message`. Передайте текст или ID загруженных файлов. При `steer: true` работающий Claude или Codex получает сообщение в том же ходе. Если это невозможно, ядро прерывает ход адресата и начинает новый с этого сообщения. Ожидающие ходы адресатов заменяются |
| PUT | `/api/rooms/{id}/archive` | `{archived: boolean}` | `Room`. Значение `false` возвращает чат из архива |
| PUT | `/api/rooms/{id}/parent` | `{parent_id: string или null}` | `Room`. ID связывает чат с родительским, `null` снимает связь. Циклическую ссылку сервер отклоняет |
| POST | `/api/rooms/{id}/clear-context` | — | `Room`. Сохраняет историю, добавляет сообщение `clear` и сбрасывает сессии. Доступно в обычном чате после завершения или остановки всех ходов, включая очередь |
| POST | `/api/rooms/{id}/compact-sessions` | `{agent?: "claude" или "codex", wish?: string}` | `Room`. Claude Code и Codex сжимают свои сессии, `sessions` не меняются. Без `agent` сжимают все, кто отвечал в чате. `wish` до 4000 символов учитывает только Claude. По завершении приходит сообщение `compact` от имени агента |
| POST | `/api/rooms/{id}/agents/{agent}/reset` | — | `Room`. Один агент забывает разговор: его сессия удаляется, номер последнего забытого сообщения хранит `forgot` |
| POST | `/api/rooms/{id}/aside` | `{agent: "claude" или "codex", question, stream?: boolean}` | `{answer}`. С `stream: true` приходит `application/x-ndjson` с нулём или несколькими снимками `{preview}` и последней строкой `{answer}` или `{error}`. Вопрос до 8000 символов к временной копии сессии. Основной ход продолжается. Лимит ожидания 5 минут, разрыв запроса останавливает только ответ на вопрос |
| GET | `/api/rooms/{id}/attachments?key=<UUID>` | Проверка после отмены | ID ещё не отправленного вложения с этим ключом в текущей комнате или `null`. |
| POST | `/api/rooms/{id}/attachments?name=<имя>[&key=<UUID>]` | сырые байты файла, до 100 МиБ | `Attachment`. Пока вложение в черновике, повтор с тем же ключом и содержимым возвращает ту же копию; другое имя или содержимое с тем же ключом — ошибка. Передайте ID вложения в сообщении. Путь к файлу попадает в промпт, картинки Codex получает через `-i` |
| GET | `/api/rooms/{id}/file?path=…` | — | Байты файла, поддерживается `Range`. Относительный путь считается от рабочей папки. Разрешены файлы рабочей папки, каталога данных этого чата и дополнительных папок проекта. Чувствительные имена блокируются |
| POST | `/api/rooms/{id}/handoff` | `{title?, model?: {agent, model, effort, fast}}` или без тела | `Room`. Создаёт дочерний чат в той же папке с новыми сессиями и выдержкой из истории. По умолчанию наследует настройки агентов |
| GET | `/api/prompts` | — | `SavedPrompt[]` |
| GET | `/api/prompts/history` | — | До 40 уникальных недавних запросов пользователя из всех чатов, новые сверху. Поля — `text, room_title, ts` |
| POST | `/api/prompts` | `{id?, title?, text}` | `SavedPrompt` — без id создаёт, с id обновляет; пустой title = начало текста |
| DELETE | `/api/prompts/{id}` | — | `{ok}` |
| POST | `/api/rooms/{id}/stop` | — | `{ok}` — остановить всех агентов комнаты |
| POST | `/api/rooms/{id}/agents/{agent}/stop` | — | `{ok}` — остановить ход и снять ожидающие ходы выбранного агента |
| PUT | `/api/rooms/{id}/target` | `{target}` | `{ok}` |
| PUT | `/api/rooms/{id}/mode` | `ChatMode` или `null` | `{ok}`. Запоминает режим чата, но работу не начинает. По нему стартует задание с провода доски |
| PUT | `/api/rooms/{id}/agents/{agent}` | `AgentSettings` | `Room`. Адресат задаётся значением `AgentId`. Настройки действуют со следующего хода |
| GET | `/api/models` | — | `{claude: ModelInfo[], codex: ModelInfo[]}`. Оба списка сообщают CLI без запроса к модели. Если Claude Code не ответил, список берётся из ядра без ускорения |
| GET | `/api/rooms/{id}/context` | — | `ContextReport` для сессии Claude в этом чате. Отвечает открытый процесс Claude Code, а если его нет или он занят, отдельный запуск на несколько секунд. Модель не вызывается. Ошибка, если Claude ещё не отвечал или его версия не сообщает разбивку |
| GET | `/api/acp-profiles` | — | `{profiles: {id, name, alias, enabled}[], disabled_agents: AgentId[]}`. Включает данные архивных профилей для подписей в истории |
| GET | `/api/limits` | — | `{claude: Limits\|null, codex: Limits\|null}` — последние известные, хранятся между запусками |
| POST | `/api/limits/refresh` | — | `{claude, codex, failed: AgentId[]}`. При сбое возвращает последние известные лимиты, указывает провайдера в `failed` и сохраняет причину в `limits.*.error`, не меняя `updated_at`. `?claude=false` — только Codex, `?codex=false` — только Claude |
| GET | `/api/tokens?room_id=…&limit=…` | — | `{entries: TokenUsage[], comparison: {before, after}}` — журнал расхода токенов, новые сверху, и сравнение ходов до и после сжатия. `limit` — 1…1000, по умолчанию 100. `comparison` считается по всему журналу чата: `turns, prompt_tokens, response_tokens, average_prompt_tokens`. Оценка — около трёх символов на токен, `context_used` и `window` приходят от провайдера |
| GET | `/api/automations` | — | `Automation[]` — расписания ядра: `id, title, room_id, prompt, schedule, weekdays, utc_offset_minutes?, catch_up, enabled, last_run?, last_status?, schedule_since?` |
| PUT | `/api/automations` | `{id?, title, room_id, prompt, schedule, weekdays?, utc_offset_minutes?, catch_up?, enabled?}` | `Automation` после сохранения. Интервал — 5…10080 минут, ежедневное время `ЧЧ:ММ`, дни недели 1…7 (пусто — каждый день). Изменение расписания начинает отсчёт заново |
| DELETE | `/api/automations/{id}` | — | `{ok: true}` |
| POST | `/api/automations/{id}/run` | — | `Automation` — запуск немедленно, не дожидаясь срока |
| GET | `/api/rooms/{id}/runs?limit=…` | — | `RunRecord[]`, новые первыми. Поля: `id, room_id, agent, created, finished?, status, prompt_seq, last_seq, retry_of?, branch?, error?, duration_ms?, first_text_ms?, activities?, response_seq?`. Статусы — `running, ok, failed, canceled, interrupted`. `first_text_ms` — время от старта хода до первого текста или действия агента; у хода без ответа не заполнено. `activities` — до пяти последних команд и инструментов хода |
| GET | `/api/rooms/{id}/artifacts` | — | `Artifact[]`, новые сверху. Поля: `id, room_id, title, kind` (`md` или `csv`), `created, updated, versions[{version, created, file, bytes}], exported_to?` |
| POST | `/api/rooms/{id}/artifacts` | `{title, kind, text}` | `Artifact` с версией `v1`. Название до 120 символов, текст до 2 МиБ, пустой текст отклоняется |
| POST | `/api/rooms/{id}/artifacts/{artifact}/versions` | `{text}` | `Artifact` с добавленной версией |
| GET | `/api/rooms/{id}/artifacts/{artifact}/versions/{n}` | — | `{version, text}` — сохранённый текст версии |
| POST | `/api/rooms/{id}/artifacts/{artifact}/export` | `{version?, replace?}` | `{path}` — выбранная (по умолчанию последняя) версия записана в `results/` рабочей папки; при `replace: false` подбирается свободное имя (`Отчёт (1).md`), при `true` файл заменяется явно; `path` относительный |
| GET | `/api/rooms/{id}/checkpoints` | — | `Checkpoint[]`, новые сверху; снимки другой рабочей папки не показываются. Поля: `id, room_id, created, workspace, files[{path, bytes, modified_ms, sha256}], skipped, excluded_secrets` |
| POST | `/api/rooms/{id}/checkpoints` | — | `Checkpoint` — снимок файлов рабочей папки: до 400 файлов, каждый до 1 МиБ, всего до 20 МиБ; `.git`, `node_modules`, `target`, `dist` и подобные каталоги пропускаются; символические ссылки и junction не читаются, секреты (`.env*`, ключи, `.ssh`, `.aws`) исключаются и считаются в `excluded_secrets` |
| GET | `/api/rooms/{id}/checkpoints/{checkpoint}/preview?path=…` | — | `{path, status, snapshot_bytes, current_bytes, snapshot_text, current_text, truncated}`. `status` — `same`, `changed` или `missing`; читается не больше 64 КиБ, тексты обрезаны до 4000 символов; секреты не показываются |
| POST | `/api/rooms/{id}/checkpoints/{checkpoint}/restore` | `{paths: string[]}` | `{restored, unchanged, skipped[{path, reason}], failed[{path, reason}], backup?}` — сравнение по sha256: совпавшие файлы попадают в `unchanged`; изменённые без хода агента после снимка и во время хода пропускаются; сбой одного файла не останавливает остальные и попадает в `failed`; перед перезаписью текущие версии копируются в `backup/` с уникальным именем, запись идёт через временный файл, восстановленным файлам возвращается время снимка |
| POST | `/api/rooms/{id}/branch` (при `before: true` — до выбранной пользовательской реплики, не включая её) | `{seq, title?}` | `Room` — новый чат с копией истории до сообщения `seq`, без сессий агентов и курсоров. Ссылка на исходный чат — `parent_id`, происхождение — `branch: {room, seq}` |
| POST | `/api/runs/{id}/retry` | — | `Room` — повтор сбойного запуска: курсор агента возвращается к сообщению, с которого ход сорвался. Новый запуск ссылается на исходный через `retry_of`. Повтор разрешён только для `failed`, `canceled` и `interrupted` |
| GET | `/api/canvas` | — | `{revision, boards: Board[], words}` — доска чатов. `words` содержит последние слова чатов на доске: `{author, kind, ts, text, asks}`, где `asks` означает, что агент ждёт ответа |
| PUT | `/api/canvas/{board}` | `{revision, nodes: Node[], wires: Wire[]}` | `{revision}`. Сейчас доска одна, её ID — `main`. Если `revision` устарела, правка отклоняется: перечитайте доску. Провода с `wait` не могут образовывать круг. Форму линии задают `from_side`, `to_side` (`top`, `right`, `bottom`, `left`) и `bends` (до 24 изгибов `{at, x, y}`): без них провод ведёт окно. Окна удалённых чатов и провода без концов ядро убирает само |
| GET | `/api/shtab` | — | `{version, revision, agents, tasks, events}` — снимок «Штаба». `revision` целая, даты в UTC RFC3339, необязательные значения выходят как `null`. `Agent`: `{id, kind, name, status, room_id, project, line, question, error, last_opened_at, updated_at, run_id}`; `kind` — `chat`, `dot`, `duet`; `status` — `working`, `waiting`, `idle`, `stale`, `disconnected`; у чата `id` равен `room_id`. `Task`: `{id, title, status, agent_id, updated_at}`, статусы `queued`, `working`, `review`, `waiting`, `done`. `Event`: `{id, agent_id, text, at}`. Служебные чаты сценариев и участников команды не показываются. Первые Dot и Duet имеют ID `dot` и `duet`, добавленные — `cloud-` и 32 шестнадцатеричных знака. Пока агент не прислал отчёт по MCP, он `disconnected`. Поле `shared` содержит профили, память, версии файлов, предложения, неделю календаря, запуски, `bases` (адрес, с которым выдана ссылка), `mail` (почта Dot) `texts` (полный текст длинной задачи) и `talk` (лента общего чата). Ключи и их хеши в снимок не входят. Строки работы короткие, без секретов, команд и содержимого файлов |
| POST | `/api/shtab/action` | `{op, …}`: `add`, `profile`, `remove`, `prompt`, `permission`, `rotate {id, base?}`, `revoke`, `mail {id, mail}`, `dispatch {title, targets}`, `say {text, to}` и `talk_move {id, from, to}` для общего чата (`{id}` в ответе), `note`, `file_write`, `propose` и другие | `{result}`. `rotate` возвращает ключ один раз. Задача длиннее 100 000 знаков отклоняется с `task_too_long`, строка с секретом — с `sensitive_note` |
| POST | `/shtab/mcp/{key}` | JSON-RPC 2.0, только на адресе телефона или на адресе для Dot и Duet | Инструменты «Штаба» и события `message.created` для одного агента, см. [SHTAB.md](SHTAB.md) |
| GET | `/api/shtab/revision` | — | `{revision}` — текущий номер версии для сверки после возврата экрана или обрыва связи |
| PUT | `/api/shtab` | `{revision, tasks}` или `{revision, opened}` (`opened` — `dot` или `duet`, время фиксирует сервер) | Свежий снимок. При устаревшей `revision` — HTTP 409 со свежим снимком, без перезаписи. Хранится в `shtab.json` (`version: 1`), запись атомарная через временный файл, испорченный файл откладывается в `shtab.broken.json`. Поле `reserved` хранит запас номеров `revision` для живых событий; правки человека пишутся сразу. Задачи принимают необязательные `id` и `updated_at`: сервер заполнит их сам |
| POST | `/api/runs/{id}/repeat` | — | `Room` — повтор с шага записи: чат получает то же сообщение ещё раз и отвечает заново, дальше работа идёт по проводам |
| GET | `/api/replays` | — | До 20 записей прогонов: `{id, title, lanes, turns, passes, tokens, estimated, seconds, broken?}`. `lanes` — окна, `turns` — кто когда работал (`x` и `end` от 0 до 1 — место на ленте), `passes` — что кому передано, `broken` — номер хода, на котором сломалось |
| POST | `/api/canvas/arrange` | `{kind: "grid" \| "row" \| "groups", boxes: {id, x, y, w, h, group?, title?, rank?}[], wires?: [string, string][], aspect?}` | `{spots: Record<string, {x, y}>, labels: {text, count, x, y}[]}` — новые места окон. Доску не меняет |
| PUT | `/api/rooms/{id}/resume` | `{agent, wait: boolean}` | `{ok}` — продолжить самому, когда обновится лимит. `wait: false` отменяет ожидание |
| POST | `/api/rooms/{id}/agents/{agent}/raise` | `{accept: boolean}` | `Room` — взять модель на ступень выше и решить заново или отказаться. Доступно, когда выбрано «Подобрать самому» |
| GET | `/api/rooms/{id}/changes/{seq}?path=…&part=…` | — | `{diff}` — разница одного файла с карточки изменений. `part` — номер репозитория, если в папке их несколько |
| PUT | `/api/rooms/{id}/changes/{seq}` | `{undo: boolean}` | `{ok}` — отменить правки ответа или вернуть их. Если файлы с тех пор изменились, ядро отказывает |
| GET | `/api/computer` | — | `{ready, version, codex, holder?, ask?}` — установлен ли agent-desktop, кто управляет компьютером и о чём спрашивает |
| POST | `/api/computer/answer` | `{id, answer: "yes" \| "always" \| "no"}` | То же состояние. Ответ на вопрос о программе |
| POST | `/api/computer/stop` | — | То же состояние. Останавливает агента, который управляет компьютером |
| PUT | `/api/rooms/{id}/computer` | `{on: boolean}` | `{ok}` — разрешить агентам чата управлять программами |
| POST | `/api/rooms/{id}/pair` | `{task, doer, reviewer, max_rounds?: 1–3, attachments?: string[]}` | `PairRun` — «Сделать и проверить». `doer` выполняет задачу, `reviewer` (`claude` или `codex`) проверяет в режиме `read`, `doer` исправляет. По умолчанию не больше двух проверок. Состояние лежит в `Room.pair`, итог приходит сообщением `kind: "pair"` с блоком `mecode-pair` |
| GET | `/api/agents/ready` | — | `{claude: {version, signed_in}, codex: {…}}`. `version: null` — программа не найдена, `signed_in: null` — CLI не сообщил о входе. Запускает оба CLI |
| POST | `/api/rooms/{id}/code` | `{program, ops, limits?}` | `CodeRunRecord` — итог вызова Code Mode: `status, output, error, sandboxed, subqueries, truncated, duration_ms`. Программа до 20 000 символов, операции из `list_files, read_file, search, count_lines`, лимиты — тайм-аут, размер результата и число подзапросов. Запуск без изоляции ОС через API не выдаётся |
| POST | `/api/rooms/{id}/code/cancel` | — | `{canceled: bool}` — отмена действующего вызова; завершается дерево процессов |
| GET | `/api/rooms/{id}/code-runs?limit=…` | — | `CodeRunRecord[]` — журнал вызовов чата, новые первыми, `limit` 1…200 |
| GET | `/api/skills?room=…` | — | Массив объектов `{name, description, source}`, где источник — `claude`, `codex` или `project`. ID чата нужен для включения навыков его проекта |
| GET | `/api/settings` | — | `Preferences`. В словарях переменных среды значения заменены пустыми строками |
| PUT | `/api/settings` | `Preferences` | Заменяет общие настройки, сохраняя переменные среды. Возвращает `Preferences` |
| PATCH | `/api/settings` | Изменяемые поля `Preferences` | Объединяет вложенные поля, сохраняет переменные среды и возвращает `Preferences`. Например, `{"acp_agent":{"bin":"opencode","args":["acp"]}}`. `language` — код языка окна, от него зависят инструкции агентам. Пустой означает русский |
| PUT | `/api/settings/environment` | `{project?, name, value?}` | `Preferences`. Без пути `project` меняется общая переменная. Отсутствие `value` или значение `null` удаляет её |
| GET | `/api/settings/concurrency` | — | `{running: number, queued: number}` — число активных и ожидающих ходов во всех чатах |
| GET | `/api/push/key` | — | `{public_key: string}`. Открытый ключ VAPID в Base64URL без заполнения |
| PUT | `/api/push/subscriptions` | `{endpoint: string}` | HTTP 204 после добавления адреса подписки или при повторной регистрации того же адреса |
| DELETE | `/api/push/subscriptions` | `{endpoint: string}` | HTTP 204 после снятия подписки, в том числе если её уже нет |
| GET | `/api/mcp/servers` | — | `McpServerView[]` — реестр MCP-серверов целиком, включая отключённые (`disabled: true`). Поля — `id, name, command, args, env, disabled?` |
| PUT | `/api/mcp/servers/{id}` | `{name, command, args, env, disabled?}` | `McpServerView[]` после сохранения. ID — латинские буквы и цифры, до 64 символов |
| DELETE | `/api/mcp/servers/{id}` | — | `McpServerView[]` после удаления |
| GET | `/api/devices` | — | `{devices: {id, name, created_at, last_seen_at, revoked, access}[]}` — привязанные устройства. `access: "full"` — телефон с полным окном |
| POST | `/api/devices/pairing-codes` | — | `{code, ttl_sec}` — одноразовый код привязки. Действует 5 минут, не более 8 активных одновременно |
| POST | `/api/devices/pair` | `{code, name?}` | `{id, name, token}` и `Set-Cookie: mecode_device=…` на год. Код одноразовый; на сервере хранится только SHA-256 токена |
| DELETE | `/api/devices/{id}` | — | `{ok}` — отзыв доступа: сессия устройства перестаёт действовать немедленно |

Ошибки операций ядра возвращаются как HTTP 400 с JSON `{error: string}`. У файлового маршрута ответы 403 и 404 текстовые. Поля `Preferences` и их значения по умолчанию описаны в [структуре настроек ядра](../crates/mecode-core/src/preferences.rs).

Доступ через HTTPS-прокси: данные и команды требуют входа владельца (заголовок `X-Mecode-Authenticated`, который выставляет прокси) или cookie привязанного устройства. Без входа отдаются только оболочка интерфейса (`/`, `/notifications.js`, `/mecode.webmanifest`, `/mecode.png`) и обмен кодом привязки (`/api/devices/pair`); данные комнат ими недоступны. Устройство не управляет списком устройств: выдача кодов и отзыв — только владелец.

**Вход с телефона** ([PHONE.md](PHONE.md)) — отдельный слушатель `127.0.0.1:8460`, к нему ведёт туннель Cloudflare. Он отдаёт файлы окна и тот же API, но пускает только с cookie `__Host-mecode_phone` и с адреса, который сейчас действует. Из бота Telegram cookie выдаёт `POST /api/devices/telegram {data}` по подписи мини-приложения. Заголовкам прокси он не верит. Закрыты `/api/devices`, `/api/mcp`, `/api/settings/environment` и `/api/computer/mcp`. Команды окна идут через `POST /api/app/command {cmd, args}`: разрешён короткий список из `desktop/src/phone.rs`, остальные отвечают «Это действие доступно на компьютере».

`POST /api/computer/mcp` — вход для агентов по MCP. Ключ API там не нужен: у каждого хода свой ключ, и он открывает только инструменты управления компьютером.

Именованные профили ACP хранятся в `acp_profiles` с версией схемы `1`. При создании клиент генерирует UUID и отправляет PATCH в `/api/settings`.

```json
{
  "acp_profiles": {
    "entries": {
      "acp-12345678-1234-4234-8234-123456789abc": {
        "name": "OpenCode",
        "alias": "opencode",
        "launch": { "bin": "opencode", "args": ["acp"] }
      }
    }
  }
}
```

Для архивации передайте `"archived": true` в записи профиля. Профиль останется доступен для подписей к старым сообщениям. Для изменения программы или аргументов создайте новый профиль, поскольку сессии принадлежат конкретной команде запуска. Полная замена настроек сохраняет реестр, который меняется через PATCH. Событие `acp_profiles_changed` сообщает клиенту, что нужно перечитать список.

Маршруты Web Push доступны при запуске самостоятельного сервера с `--public-origin` и `MECODE_WEB_PUSH_KEY_FILE`. Сервер принимает HTTPS-адреса поддерживаемых служб доставки и посылает пустой сигнал о новом ответе агента. Текст уведомления формирует браузер. [Настройка Web Push](SELF-HOST.md#уведомления-при-закрытой-вкладке)

Ядро отправляет событие `limits` при получении новых данных о лимитах. Десктоп дополнительно запрашивает лимиты каждые 15 минут. Заполнение контекста приходит в `context_updated` посреди хода и в `room_updated` в его конце.

### Веб-поиск и извлечение источников

| Метод | Путь | Тело | Ответ |
| --- | --- | --- | --- |
| POST | `/api/research/search` | `{query: string, limit?: number}` | `Source[]`. Запрос до 300 символов, по умолчанию пять результатов, максимум восемь |
| POST | `/api/research/fetch` | `{url: string}` | `{source: Source, text: string, truncated: boolean}`. Поддерживаются публичные HTML и текстовые страницы |
| POST | `/api/research/message` | `{question: string, urls: string[]}` | `{text: string}`. Принимает от одного до пяти адресов. Ошибки отдельных страниц добавляются в черновик, если удалось прочитать хотя бы один источник |

`Source` содержит `title`, `url`, `snippet`, `fetched_at`. Черновик вставляется в композер. Отправка агенту идёт через обычный маршрут сообщений. Сервер сохраняет метаданные открытых источников в `research.jsonl`.

### Автопилот

| Метод и путь | Назначение |
|---|---|
| `GET /api/rooms/{id}/persistent` | Состояние работы или `null`, если запусков ещё нет |
| `POST /api/rooms/{id}/persistent` | Начать. Передайте `objective`, `agent` и при необходимости `max_rounds` (1–500, по умолчанию 50), `max_minutes` (1–1440, по умолчанию 120), `max_tokens`, `queue` (следующие цели) и `attachments` |
| `POST /api/rooms/{id}/persistent/pause` | Пауза после текущего шага |
| `POST /api/rooms/{id}/persistent/resume` | Продолжить после паузы |
| `POST /api/rooms/{id}/persistent/extend` | Продолжить, когда кончились шаги, время или бюджет: добавляет столько же, сколько было при запуске |
| `POST /api/rooms/{id}/persistent/stop` | Остановить |

Работать может любой включённый агент. Модели через API сначала нужен доступ к файлам проекта (`enable_files`). `steps` в состоянии — что сделано на каждом шаге словами агента, `hold` — пауза до ответа агента человеку, `retry_at` — время повтора после сбоя. Итог приходит сообщением `kind: "persistent"` с блоком `mecode-pilot`. Уровень рассуждения Persistent в каталоге Codex выбирается отдельно и к автопилоту не относится.

Для управления аккаунтами десктоп вызывает команду Tauri `cli_accounts` с `provider` (`codex` или `claude`) и `op`. Для предпросмотра запроса Codex используется команда `codex_request`. [Настройка профилей и контекста](SETTINGS.md#аккаунты-codex-и-claude-code).

## События: WebSocket `ws://127.0.0.1:7878/api/events?token=<ключ>`

Один сокет на все комнаты, JSON по одному событию в сообщении:

```ts
{ type: "message",      room_id: string, message: Message }
{ type: "agent_status", room_id: string, agent: AgentId, busy: boolean }

// План агента изменился. Приходит целиком. После хода сохраняется сообщением kind: "activity" вида
// "План: пояснение\n[x] готово\n[~] выполняется\n[ ] ожидает". Планы идущих ходов есть в /history, поле plans.
{ type: "agent_plan",   room_id: string, agent: AgentId,
  plan: { note?: string, steps: { text: string, state: "pending" | "in_progress" | "completed" }[] } }
{ type: "agent_queued", room_id: string, agent: AgentId, queued: boolean }
{ type: "message_passed", room_id: string, agent: AgentId, seq: number, read: boolean } // сообщение передано в идущий ход; read — агент его прочитал
{ type: "room_updated", room: Room }
{ type: "context_updated", room_id: string, agent: AgentId, usage: ContextUsage, report?: ContextReport }
{ type: "room_deleted", room_id: string }
{ type: "delta",        room_id: string, agent: AgentId, text: string }
{ type: "limits",       agent: AgentId, limits: Limits }
{ type: "links_used",   room_id: string, agent: AgentId, wires: { board: string, from: string, to: string }[] } // агент получил содержимое связанных окон доски
{ type: "memory_used",  room_id: string, agent: AgentId, note_ids: string[], notes: string[], folders: number, instructions: boolean }
{ type: "canvas_changed", revision: number } // доску изменило ядро: команда поставила на неё свои окна
{ type: "shtab_changed", revision: number } // «Штаб» изменился: задачи, открытие сайта или состояние чатов
{ type: "computer", state: { ready, version, codex, holder?, ask? } } // кто управляет компьютером и о чём спрашивает
{ type: "resync" }   // клиент отстал — перечитать комнаты/сообщения через REST
```

### Синхронизация «Штаба»

Клиент `desktop/ui/shtab-client.js` создаётся как `window.createShtabClient({onSnapshot, onError, standalone})` и возвращает `{show, hide, receive, connected, save, opened, reply, destroy}`. Он берёт адрес из `MECODE_API`, ключ из `MECODE_KEYS.api` и не мешает входу с телефона через cookie.

- Первый `show()` читает полный `GET /api/shtab` один раз. Возврат после `hide()` и `connected()` сверяют `GET /api/shtab/revision` один раз; полный снимок читается только при другой версии.
- При `standalone: true` клиент сам держит WebSocket `/api/events` и закрывает его вместе с экраном; иначе события передаёт `app.js` через `receive(event)`.
- `shtab_changed` с прежней версией и повторные ответы отбрасываются. Скрытый экран не делает запросов, не опрашивает сервер по таймеру и не открывает соединений.
- `save(tasks)` отправляет `PUT /api/shtab {revision, tasks}`, `opened(id)` — `{revision, opened}`, `reply(roomId, text)` — обычное `POST /api/rooms/{id}/messages {text}`. Ответ пользователю не вызывает модель: его запускает обычная очередь чата.
- При HTTP 409 клиент не затирает чужие правки: собирает свежие задачи сервера с локальными изменениями (по ID), поднимает `revision` до серверной и сразу повторяет `PUT /api/shtab` с новой версией и собранным списком. Всего делается до 5 попыток; `opened(id)` повторяется так же. Если прошла хотя бы одна попытка, пользователь не видит ошибки. `onError` вызывается только после последней неудачной попытки — с `code: "conflict"`, `revision`, `snapshot` и `tasks`; правка при этом остаётся в `pendingLocal` и подмешивается к следующим снимкам, пока не сохранится.
- `save(tasks)` и `reply(roomId, text)`, принятые до `hide()`, доводятся до сервера вместе с повторами конфликтов, даже если экран закрыли сразу. Новые вызовы `save()` и `reply()` у скрытого клиента по-прежнему возвращают `null` и ничего не запрашивают.
- Живые события меняют `revision` в памяти. В `shtab.json` поле `reserved` хранит запас номеров (по 1000): диск переписывается только при его исчерпании, а при загрузке `revision = max(revision, reserved)`, поэтому после перезапуска номер не становится меньше уже выданного. Старый файл без `reserved` читается как раньше; правки человека (`save_shtab`) пишутся на диск сразу.

У сообщения-ошибки в событии и в истории есть поле `issue: { id, agent? }`: разбор причины (`limit`, `auth`, `offline`, `overloaded`, `missing` и другие). На диск он не пишется.

По умолчанию каждое событие `delta` содержит весь накопленный текст. Заменяйте им предыдущий черновик. Убирайте черновик при получении `message` с видом `chat` или `error` от того же автора либо `agent_status` с `busy: false`.

Своё отправленное сообщение тоже приходит событием `message`: рисовать по событию, не по ответу POST,
иначе будет дубль. При обрыве — переподключиться и перечитать `/api/rooms/{id}/messages`.

### Подписка на черновики открытых чатов

Чтобы получать только изменения текста, отправьте в WebSocket `{"type":"reset_previews"}`. Затем подпишитесь на каждый открытый чат. При повторном открытии увеличивайте целое число `generation`. Подписки действуют только в этом соединении.

```json
{"type":"watch","room_id":"r","generation":1}
```

| Событие | Действие клиента |
|---|---|
| `previews` | Заменить черновики чата снимком `texts`. Ключи — идентификаторы авторов. Пустой объект удаляет прежние черновики |
| `preview` | Для автора `agent` дописать `text`, если `append: true`, иначе заменить текст целиком. Если начало потерялось, повторить `watch` с новым номером |
| `writing` | Обновить отметку активности автора. Текста нет. Для фоновых чатов первое уведомление приходит сразу, следующие при непрерывной печати — не чаще раза в секунду |

Учитывайте `previews` и `preview` только при совпадении `room_id` и `generation` с текущей подпиской. Готовые сообщения по-прежнему приходят через `message`. При закрытии чата отправьте `{"type":"unwatch","room_id":"r"}`. После `resync` или переподключения повторите сброс и подписки. Историю в этом режиме можно запрашивать с `streamed=true`.

## Правила маршрутизации (для подсказок в UI)

- `@claude`, `@codex` и `@acp` выбирают конкретных агентов. `@all`, `@both`, `@все` и `@оба` выбирают всех включённых. Для Claude и Codex также действуют `@клод` и `@кодекс`. Без упоминаний используется `default_target` комнаты.
- Агент упоминает `@другого` → тот просыпается и видит реплику. Подряд без пользователя — не больше
  `max_agent_hops` (по умолчанию 8), потом системное сообщение о паузе.
- Агенты видят только `kind: "chat"`. `activity` и `error` — только для человека.

## Встраивание в Tauri

```rust
let hub = mecode_core::Hub::new(cfg, &data_dir)?;
let keys = mecode_server::ApiKeys::random();
let (addr, _server) = mecode_server::serve(hub, 0, keys.clone()).await?;  // 0 = свободный порт; addr и keys отдать во фронтенд
```

В CSP окна нужно разрешить `connect-src http://127.0.0.1:* ws://127.0.0.1:*`.
