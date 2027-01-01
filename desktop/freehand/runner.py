"""Mecode's one-turn JSONL bridge to the Microsoft FreeHand runtime (no terminal UI)."""
from __future__ import annotations

import json
import os
import re
import sys
import uuid
from pathlib import Path

ROOT = Path(__file__).resolve().parent
sys.path.insert(0, str(ROOT))  # python -I: never import modules from the project directory
from freehand import __version__
from mcp_tools import McpTools
from freehand.runtime import auth, providers
from freehand.runtime.agent import image_part, write_json
from pace import Gate, PacedAgent


def emit(kind, **fields):
    print(json.dumps(dict(type=kind, **fields), ensure_ascii=False), flush=True)


def observe(kind, data):
    if kind == 'stream' and data['event'] == 'response.output_text.delta':
        emit('delta', text=data['data'].get('delta', ''))
    elif kind == 'tool_start':
        args = data.get('args') or {}
        if isinstance(args, dict):
            # Forward only fields needed by Mecode, never MCP call arguments.
            emit('tool_start', name=data.get('name'), command=args.get('command'),
                 description=args.get('description'), server=args.get('server'), tool=args.get('tool'))
    elif kind == 'tool_end' and data.get('name') == 'bash':
        emit('shell_end', text=str(data.get('result') or ''))
    elif kind == 'retry':
        emit(kind, wait_s=data['wait_s'])
    elif kind in ('transcript_edit', 'compaction_start'):
        emit(kind)


def catalog():
    base = os.getenv('MECODE_FREEHAND_CHAT_URL')
    store = auth.Store()
    if base:
        token = providers.api_key('MECODE_FREEHAND_API_KEY')
    elif store.has_login():
        token = store.access_token()
    else:
        token = providers.api_key('OPENAI_API_KEY')
        if not token:
            raise ValueError('Войдите через ChatGPT или настройте API.')
    try:
        data = auth.get_json((base or auth.RESOURCE).rstrip('/') + '/models', token, timeout=8)
        # Authentication stays here. Rust normalizes both catalog formats.
        fields = ('id', 'slug', 'name', 'display_name', 'visibility',
                  'supported_reasoning_levels', 'supported_reasoning_efforts')
        return [{k: entry[k] for k in fields if k in entry}
                for entry in data.get('models') or data.get('data') or [] if isinstance(entry, dict)]
    except Exception:
        raise ValueError('Каталог недоступен. Проверьте подключение и повторите запрос.') from None


def run(request):
    if os.name == 'nt':
        from freehand.runtime.windows import bind_process_tree
        bind_process_tree()
    cwd = Path(request['workspace']).resolve(strict=True)
    sid = request.get('session')
    if sid is not None and not re.fullmatch('[a-f0-9]{32}', sid):
        raise ValueError('Некорректный ID сессии FreeHand.')
    folder = auth.home() / 'sessions' / (sid or uuid.uuid4().hex)
    # An explicitly configured chat endpoint never inherits OpenAI credentials.
    chat_url = os.getenv('MECODE_FREEHAND_CHAT_URL')
    config = dict(workdir=str(cwd), model=request['model'], reasoning_effort=request['effort'] or 'high',
                  shell_environment_policy={'ignore_default_excludes': False}, unbounded_connection_retries=False)
    if chat_url:
        # Настройка модели из карточки подключения. Поля уже готовы, уровень рассуждения уходит ровно тем, какой выбрали.
        tuning = request.get('tuning') or {}
        body = dict(tuning.get('body') or {})
        # «Авто» оставляет поле из карточки или не отправляет ничего. У обычного
        # Chat Completions без специального формата FreeHand сам уровень не подставит.
        effort = request['effort']
        config['reasoning_effort'] = effort or None
        if effort:
            host, _, slug = providers._chat_target(chat_url, request['model'])
            if providers._chat_effort(effort, host, slug):
                body.pop('reasoning_effort', None)
            else:
                body['reasoning_effort'] = effort
        config.update(max_output_tokens=body.pop('max_tokens', None), request_extra=body or None, stream=not tuning.get('whole'))
        key_env = ('MECODE_FREEHAND_CONNECTION_KEY' if 'MECODE_FREEHAND_CONNECTION_KEY' in os.environ
                   else 'MECODE_FREEHAND_API_KEY')
        config.update(provider='openai-chat', api_base=chat_url.rstrip('/'), api_key_env=key_env)
    elif not (auth.Store().has_login() or providers.api_key('OPENAI_API_KEY')):
        raise ValueError('Войдите в ChatGPT в настройках FreeHand или задайте OPENAI_API_KEY.')
    if not chat_url and auth.Store().has_login():
        config['context_window'] = request.get('plan_window')
    if sid:
        previous = json.loads((folder / 'config.json').read_text(encoding='utf-8'))
        if (Path(previous['workdir']) != cwd or previous.get('api_base') != config.get('api_base')):
            raise ValueError('Папка или API сессии FreeHand изменились. Начните новый чат.')
    else:
        folder.mkdir(parents=True)
        (folder / 'prompt.md').write_bytes((ROOT / 'freehand/prompt.md').read_bytes())
    images = []
    for path in request['images'][:8]:
        image = Path(path)
        if image.stat().st_size <= 4_000_000 and (part := image_part(image.read_bytes())):
            images.append(part)
    agent = PacedAgent(folder, Gate(request.get('pace')), lambda until, refused: emit('pace', until=until, refused=refused))
    agent.log_to_stderr = False
    agent.login_hint = 'Настройки → Экспериментальные функции → Войти через ChatGPT'
    agent.observer = observe
    write_json(folder / 'config.json', config)
    if not agent.start():
        agent.save_meta()  # a stop during the first command must leave a resumable session
    before = agent.meta.copy()
    emit('session', id=folder.name)
    with McpTools(request.get('mcp'), cwd) as agent.mcp:
        status, reply = agent.submit(request['prompt'], images)
    counts = {key: agent.meta[key] - before[key] for key in
              ('input_tokens', 'output_tokens', 'cached_tokens', 'cache_write_tokens')}
    emit('usage', **counts, used=agent.meta['last_context_tokens'], window=config.get('context_window'), model=agent.cfg['model'])
    emit('text' if status == 'replied' else 'error', text=reply or status)


def main():
    if sys.version_info < (3, 10):
        raise RuntimeError('FreeHand: требуется Python 3.10 или новее.')
    if os.name == 'nt':
        from freehand.runtime.windows import bash
        bash()
    mode = sys.argv[1]
    if mode == 'turn':
        run(json.load(sys.stdin))
    elif mode == 'models':
        print(json.dumps(catalog()))
    elif mode in ('login', 'status'):
        store = auth.Store()
        if mode == 'login':
            auth.login(store, notify=lambda _: None, timeout=180)
        print(json.dumps({'version': __version__, 'chatgpt': store.has_login(),
                          'api_key': bool(providers.api_key('OPENAI_API_KEY')),
                          'chat_url': bool(os.getenv('MECODE_FREEHAND_CHAT_URL'))}))
    else:
        raise ValueError('Неизвестный режим FreeHand')


if __name__ == '__main__':
    try:
        main()
    except Exception as exc:
        sys.exit(f'FreeHand: {exc}')
