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
from freehand.runtime.agent import Agent, image_part, write_json


# Windows from Microsoft FreeHand 0.1.5 session.CONTEXT_WINDOWS, only for the ChatGPT plan.
PLAN_WINDOWS = {
    'gpt-6.2-astra': 1050000, 'gpt-6.2-sol': 1050000, 'gpt-6.1-terra': 1050000,
    'gpt-6.1-sol': 500000, 'gpt-6-astra': 272000, 'gpt-6-sol': 272000, 'gpt-6-luna': 272000,
    'gpt-5.6-sol': 272000, 'gpt-5.6-terra': 272000, 'gpt-5.6-luna': 272000,
}


def emit(kind, **fields):
    print(json.dumps(dict(type=kind, **fields), ensure_ascii=False), flush=True)


def observe(kind, data):
    if kind == 'stream' and data['event'] == 'response.output_text.delta':
        emit('delta', text=data['data'].get('delta', ''))
    elif kind == 'tool_start':
        args = data.get('args') or {}
        if data.get('name') in ('mcp_list', 'mcp_call'):
            if isinstance(args, dict):
                emit('activity', text=f"MCP · {str(args.get('server'))[:64]} · {str(args.get('tool') or 'список инструментов')[:128]}")
            return
        command = str(args.get('command') or 'Git Bash')
        if data.get('name') == 'bash':
            emit('shell_start', text=command)
        description = str(args.get('description') or '').strip()
        emit('activity', text='Bash: ' + command.split('\n', 1)[0][:300] + '\n' + description[:240]
             + ('\n' + command[:4000] if '\n' in command or len(command) > 300 else ''))
    elif kind == 'tool_end' and data.get('name') == 'bash':
        result = str(data.get('result') or '')
        status = re.search(r'(?:^|\n)\[exit (-?\d+), [\d.]+s\]$', result)
        emit('shell_end', text=result[:status.start()] if status else result,
             code=int(status[1]) if status else None, failed=status is None)
    elif kind == 'retry':
        emit('activity', text=f"FreeHand: повтор запроса через {data['wait_s']:.1f} с")
    elif kind in ('transcript_edit', 'compaction_start'):
        emit('activity', text='FreeHand: обновление контекста')


def chat_models(data):
    """The ChatGPT plan returns visible slugs, OpenAI and compatible APIs return data[].id."""
    result = {}
    for item in data.get('models') or data.get('data') or []:
        if not isinstance(item, dict) or item.get('visibility', 'list') != 'list':
            continue
        slug = item.get('slug') or item.get('id')
        if not isinstance(slug, str) or not re.fullmatch(r'[a-zA-Z0-9._:/\[\]-]{1,100}', slug):
            continue
        # Exclude dedicated media, vector and moderation APIs, not multimodal chat models.
        if re.search(r'(^|[-/])(embedding|whisper|tts|moderation|realtime|transcribe|dall-e|sora|gpt-image)(-|$)', slug, re.I):
            continue
        name = item.get('display_name') or item.get('name') or slug
        levels = item.get('supported_reasoning_levels') or item.get('supported_reasoning_efforts') or []
        efforts = [level.get('effort') if isinstance(level, dict) else level for level in levels]
        result[slug] = {'id': slug, 'name': name[:150] if isinstance(name, str) else slug,
                        'efforts': [e for e in efforts if e in ('none', 'low', 'medium', 'high', 'xhigh', 'max')]}
    return list(result.values())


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
        models = chat_models(data)
    except Exception:
        raise ValueError('Каталог недоступен. Проверьте подключение и повторите запрос.') from None
    if not models:
        raise ValueError('Сервис не вернул чат-модели. Можно добавить ID вручную.')
    return models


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
        key_env = ('MECODE_FREEHAND_CONNECTION_KEY' if 'MECODE_FREEHAND_CONNECTION_KEY' in os.environ
                   else 'MECODE_FREEHAND_API_KEY')
        config.update(provider='openai-chat', api_base=chat_url.rstrip('/'), api_key_env=key_env)
    elif not (auth.Store().has_login() or providers.api_key('OPENAI_API_KEY')):
        raise ValueError('Войдите в ChatGPT в настройках FreeHand или задайте OPENAI_API_KEY.')
    if not chat_url and auth.Store().has_login():
        config['context_window'] = PLAN_WINDOWS.get(request['model'])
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
    agent = Agent(folder)
    agent.log_to_stderr = False
    agent.login_hint = 'Настройки → Экспериментальные функции → Войти через ChatGPT'
    agent.observer = observe
    write_json(folder / 'config.json', config)
    if not agent.start():
        agent.save_meta()  # a stop during the first command must leave a resumable session
    before = agent.meta.copy()
    emit('session', id=folder.name)
    with McpTools(request.get('mcp', []), cwd) as agent.mcp:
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
