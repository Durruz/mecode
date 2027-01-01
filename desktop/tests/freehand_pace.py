"""Предел запросов в минуту на поддельном сервере: три настоящих FreeHand делят 60 запросов, никто не падает.

Минута сжата до нескольких секунд, сервер считает её так же и лишнему отвечает 429 без Retry-After и без кода.
"""
import json
import os
import re
import subprocess
import sys
import tempfile
import threading
import time
import unittest
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

RUNNER = Path(__file__).resolve().parents[1] / 'freehand/runner.py'
COMMAND = [sys.executable, '-I', '-B', '-X', 'utf8', str(RUNNER), 'turn']
MINUTE = 4.0


class Service(BaseHTTPRequestHandler):
    protocol_version = 'HTTP/1.1'

    def log_message(self, *_):
        pass

    def answer(self, status, body=b'', kind='application/json', **headers):
        self.send_response(status)
        self.send_header('Content-Type', kind)
        self.send_header('Content-Length', str(len(body)))
        for name, value in headers.items():
            self.send_header(name.replace('_', '-'), value)
        self.end_headers()
        self.wfile.write(body)

    def do_POST(self):
        data = json.loads(self.rfile.read(int(self.headers['content-length'])))
        server, task = self.server, str(data['messages'][1]['content'])
        server.bodies.append(data)
        with server.guard:
            now = time.time()
            server.seen = [at for at in server.seen if at > now - MINUTE]
            script = server.script.pop(0) if server.script else None
            refused = script is None and len(server.seen) >= server.limit
            if not refused and script is None:
                server.seen.append(now)
            server.log.append((now, 429 if refused else script[0] if script else 200))
        if script:
            return self.answer(script[0], script[1], X_Request_Id='req-42')
        if refused:
            return self.answer(429)
        steps = int(re.search(r'шагов (\d+)', task).group(1))
        done = sum(1 for message in data['messages'] if message['role'] == 'tool')
        if done < steps:
            call = {'id': f'c{done}', 'type': 'function', 'function': {'name': 'нет такого инструмента', 'arguments': '{}'}}
            message, finish = {'role': 'assistant', 'content': None, 'tool_calls': [call]}, 'tool_calls'
        else:
            message, finish = {'role': 'assistant', 'content': 'готово'}, 'stop'
        self.answer(200, json.dumps({'choices': [{'message': message, 'finish_reason': finish}],
                                     'usage': {'prompt_tokens': 900, 'completion_tokens': 5, 'prompt_tokens_details': {'cached_tokens': 890}}}).encode())


class Pace(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory(prefix='mecode-pace-')
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.server = ThreadingHTTPServer(('127.0.0.1', 0), Service)
        self.server.guard, self.server.seen, self.server.log, self.server.script, self.server.bodies, self.server.limit = threading.Lock(), [], [], [], [], 60
        self.addCleanup(self.server.server_close)
        self.addCleanup(self.server.shutdown)
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
        self.env = dict(os.environ, FREEHAND_HOME=str(self.root / 'home'),
                        MECODE_FREEHAND_CHAT_URL=f'http://127.0.0.1:{self.server.server_port}/v1', MECODE_FREEHAND_CONNECTION_KEY='not-a-real-key')

    def start(self, steps, tuning=None, effort='', **pace):
        request = dict(workspace=str(self.root), session=None, model='deepseek-v4' if tuning else 'demo', prompt=f'шагов {steps}', effort=effort, images=[], tuning=tuning,
                       pace=dict(file=str(self.root / 'pace/one.json'), minute=MINUTE + .2, **pace))
        process = subprocess.Popen(COMMAND, env=self.env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        process.stdin.write(json.dumps(request).encode())
        process.stdin.close()
        process.stdin = None
        return process

    def finish(self, process):
        out, err = process.communicate(timeout=90)
        self.assertEqual(process.returncode, 0, err.decode())
        return [json.loads(line) for line in out.splitlines()]

    def test_three_agents_share_sixty_requests_and_nobody_fails(self):
        runs = [self.finish(process) for process in [self.start(39, requests=60) for _ in range(3)]]
        self.assertEqual([events[-1]['type'] for events in runs], ['text'] * 3, [events[-1] for events in runs])
        self.assertEqual([status for _, status in self.server.log], [200] * 120, 'счётчик общий: сервис ни разу не отказал')
        times = [at for at, _ in self.server.log]
        self.assertGreaterEqual(times[60] - times[0], MINUTE, 'шестьдесят первый запрос ждал конца минуты')
        waits = [event for events in runs for event in events if event['type'] == 'pace']
        self.assertTrue(any(event['until'] for event in waits) and all(event['refused'] == 0 for event in waits), waits)

    def test_bare_refusals_are_waited_out(self):
        # Счётчик о пределе не знает: сервис отказывает сам, без Retry-After и без кода. Раньше агент падал сразу.
        self.server.limit = 6
        runs = [self.finish(process) for process in [self.start(4) for _ in range(3)]]
        self.assertEqual([events[-1]['type'] for events in runs], ['text'] * 3, [events[-1] for events in runs])
        self.assertIn(429, [status for _, status in self.server.log])
        self.assertTrue(any(event['refused'] for events in runs for event in events if event['type'] == 'pace'))

    def test_code_400_is_not_a_limit(self):
        # Без объяснения: короткий повтор, соседей не держим. Не помогло: в ошибке модель, размер и номер запроса, без ключа и текста.
        self.server.script = [(400, b'')]
        self.assertEqual(self.finish(self.start(0))[-1], {'type': 'text', 'text': 'готово'})
        self.server.script = [(400, b'')] * 3
        events = self.finish(self.start(0))
        self.assertEqual((events[-1]['type'], [event for event in events if event['type'] == 'pace']), ('error', []))
        text = events[-1]['text']
        for part in ('HTTP 400', 'demo', 'bytes', 'req-42'):
            self.assertIn(part, text)
        self.assertNotIn('not-a-real-key', text)
        self.assertNotIn('шагов', text)
        journal = next(path for path in (self.root / 'home/sessions').glob('*/log/journal.jsonl') if path.read_text(encoding='utf-8').count('unexplained_refusal') == 3)
        record = next(json.loads(line) for line in journal.read_text(encoding='utf-8').splitlines() if 'unexplained_refusal' in line)
        self.assertEqual((record['status'], record['request_id'], record['model'], record['bytes'] > 0), (400, 'req-42', 'demo', True))
        # С объяснением повтор ничего не даст.
        self.server.log.clear()
        self.server.script = [(400, b'{"error":{"message":"unsupported reasoning level, rate limit"}}')]
        events = self.finish(self.start(0))
        self.assertEqual((events[-1]['type'], len(self.server.log)), ('error', 1))
        self.assertIn('unsupported reasoning level', events[-1]['text'])

    def test_slider_for_generic_chat_model(self):
        for level in ('', 'none', 'minimal', 'low', 'medium', 'high', 'xhigh', 'max'):
            with self.subTest(level=level):
                events = self.finish(self.start(0, effort=level))
                self.assertEqual(events[-1]['type'], 'text')
                self.assertEqual(self.server.bodies[-1].get('reasoning_effort'), level or None)

    def test_model_settings_reach_the_service_as_chosen(self):
        # Уровень из карточки подключения уходит как есть. Уровень, выбранный в чате, важнее, и FreeHand пишет его словами сервиса.
        body = {'temperature': .7, 'max_tokens': 308546, 'seed': 1234, 'reasoning_effort': 'none'}
        self.assertEqual(self.finish(self.start(0, tuning={'body': body, 'whole': True}))[-1]['type'], 'text')
        sent = self.server.bodies[-1]
        self.assertEqual({name: sent.get(name) for name in ('stream', 'thinking', *body)}, {'stream': False, 'thinking': None, **body})
        self.finish(self.start(0, tuning={'body': body}, effort='high'))
        sent = self.server.bodies[-1]
        self.assertEqual((sent['reasoning_effort'], sent['stream'], sent['seed']), ('high', True, 1234))

    def test_a_spare_connection_takes_over_and_quota_is_not_waited_for(self):
        self.server.script = [(429, b'')] * 2
        events = self.finish(self.start(0, leaves=True))
        self.assertEqual((events[-1]['type'], len(self.server.log)), ('error', 2))
        self.assertIn('HTTP 429', events[-1]['text'])
        self.server.log.clear()
        self.server.script = [(429, b'{"error":{"message":"Your credit balance is too low"}}')] * 9
        (self.root / 'pace/one.json').unlink()
        events = self.finish(self.start(0))
        self.assertEqual((events[-1]['type'], len(self.server.log)), ('error', 1))


if __name__ == '__main__':
    unittest.main()
