"""Offline integration: Windows Python + FreeHand + real Git Bash, no provider account."""
import json
import os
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


class Model(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        if self.path == '/redirected':
            self.server.redirect_followed = True
        if self.headers.get('Authorization') or self.path != '/v1/models':
            return self.send_error(403)
        self.send_response(200)
        self.send_header('Content-Type', 'application/json')
        self.end_headers()
        self.wfile.write(json.dumps(self.server.catalog).encode())

    def do_POST(self):
        data = json.loads(self.rfile.read(int(self.headers['content-length'])))
        self.server.requests.append(data)
        last = data['messages'][-1]
        if self.headers.get('Authorization') != self.server.expected_auth or self.path != '/v1/chat/completions':
            return self.send_error(403)
        if self.server.redirect:
            self.send_response(302)
            self.send_header('Location', '/redirected')
            self.end_headers()
            return
        self.send_response(200)
        self.send_header('Content-Type', 'text/event-stream')
        self.end_headers()
        if len(self.server.requests) == 1:
            command = 'printf "привет" > result.txt; test -f "$FREEHAND_SESSION/transcript.json"'
            if self.server.expected_auth:
                command += '; test -z "$MECODE_FREEHAND_CONNECTION_KEY"'
            if 'cancel' in str(last) or 'timeout' in str(last):
                command = 'touch started; sleep 2; touch leaked'
            args = {'command': command, 'timeout_s': 1 if 'timeout' in str(last) else 12, 'description': 'Проверка'}
            delta = {'tool_calls': [{'id': 'demo', 'type': 'function', 'index': 0,
                                     'function': {'name': 'bash', 'arguments': json.dumps(args)}}]}
            finish = 'tool_calls'
        else:
            delta, finish = {'content': 'готово'}, 'stop'
        reply = {'choices': [{'delta': delta, 'finish_reason': finish}],
                 'usage': {'prompt_tokens': 100, 'completion_tokens': 5}}
        self.wfile.write(f'data: {json.dumps(reply)}\n\ndata: [DONE]\n\n'.encode())


class FreehandWindows(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory(prefix='Тест FreeHand (beta) ')
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.server = ThreadingHTTPServer(('127.0.0.1', 0), Model)
        self.server.requests = []
        self.server.expected_auth = None
        self.server.redirect = self.server.redirect_followed = False
        self.addCleanup(self.server.server_close)
        self.addCleanup(self.server.shutdown)
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
        self.env = dict(os.environ, FREEHAND_HOME=str(self.root / 'home'), OPENAI_API_KEY='not-a-real-key',
                        MECODE_FREEHAND_CHAT_URL=f'http://127.0.0.1:{self.server.server_port}/v1')
        self.env.pop('MECODE_FREEHAND_API_KEY', None)
        self.env.pop('MECODE_FREEHAND_CONNECTION_KEY', None)

    def request(self, text, session=None):
        return json.dumps(dict(workspace=str(self.root), session=session, model='demo',
                               prompt=text, effort='medium', images=[])).encode()

    def turn(self, text, session=None):
        result = subprocess.run(COMMAND, env=self.env, input=self.request(text, session), capture_output=True, timeout=30)
        self.assertEqual(result.returncode, 0, result.stderr.decode())
        return [json.loads(line) for line in result.stdout.splitlines()]

    def test_catalog_formats_without_leaking_openai_key(self):
        def catalog(payload):
            self.server.catalog = payload
            return json.loads(subprocess.check_output([*COMMAND[:-1], 'models'], env=self.env, timeout=15))
        models = catalog({'models': [{'slug': 'gpt-test', 'display_name': 'Тест',
                                      'supported_reasoning_levels': [{'effort': 'high'}]},
                                     {'slug': 'hidden', 'visibility': 'hide'}]})
        # Rust applies visibility, deduplication and effort filters to these fields.
        self.assertEqual(models[0]['slug'], 'gpt-test')
        self.assertEqual(models[0]['supported_reasoning_levels'], [{'effort': 'high'}])
        self.assertEqual(models[1]['visibility'], 'hide')
        api = [{'id': f'chat-{i}'} for i in range(45)]
        models = catalog({'data': [*api, {'id': 'text-embedding-3-small'}, {'id': 'chat-0'}]})
        self.assertEqual(models, [*api, {'id': 'text-embedding-3-small'}, {'id': 'chat-0'}])

    def test_edit_stream_resume(self):
        events = self.turn('начало')
        self.assertEqual([e['type'] for e in events], ['session', 'tool_start', 'shell_end', 'delta', 'usage', 'text'], events)
        self.assertEqual(events[1]['name'], 'bash')
        self.assertIn('result.txt', events[1]['command'])
        self.assertIn('[exit 0,', events[2]['text'])
        self.assertEqual(events[-1]['text'], 'готово')
        self.assertEqual(events[-2]['input_tokens'], 200)
        self.assertIn('[exit 0', next(m['content'] for m in self.server.requests[-1]['messages'] if m['role'] == 'tool'))
        self.assertEqual((self.root / 'result.txt').read_text(encoding='utf-8'), 'привет')
        sid = events[0]['id']
        again = self.turn('continue', sid)
        self.assertEqual(again[0]['id'], sid)
        self.assertEqual(again[-2]['input_tokens'], 100)
        self.assertIn('начало', str(self.server.requests[-1]['messages']))
        self.assertEqual(len(self.server.requests), 3)

    def test_timeout(self):
        self.turn('timeout')
        self.assertIn('timeout]', next(m['content'] for m in self.server.requests[-1]['messages'] if m['role'] == 'tool'))
        time.sleep(2)
        self.assertFalse((self.root / 'leaked').exists())

    def test_linked_key_is_not_in_shell_or_redirect(self):
        self.env['MECODE_FREEHAND_CONNECTION_KEY'] = 'linked-test-key'
        self.server.expected_auth = 'Bearer linked-test-key'
        self.assertEqual(self.turn('проверка')[-1]['type'], 'text')
        result = next(m['content'] for m in self.server.requests[-1]['messages'] if m['role'] == 'tool')
        self.assertIn('[exit 0', result)
        self.server.redirect = True
        events = self.turn('проверка перенаправления')
        self.assertEqual(events[-1]['type'], 'error')
        self.assertIn('302', events[-1]['text'])
        self.assertFalse(self.server.redirect_followed)

    @unittest.skipUnless(os.name == 'nt', 'Windows job object')
    def test_stop(self):
        with subprocess.Popen(COMMAND, env=self.env, stdin=subprocess.PIPE, stdout=subprocess.PIPE) as process:
            process.stdin.write(self.request('cancel'))
            process.stdin.close()
            try:
                for _ in range(150):
                    if (self.root / 'started').exists():
                        break
                    time.sleep(.05)
                self.assertTrue((self.root / 'started').exists())
            finally:
                process.kill()
        time.sleep(2.5)
        self.assertFalse((self.root / 'leaked').exists())


if __name__ == '__main__':
    unittest.main()
