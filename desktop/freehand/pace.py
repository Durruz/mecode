"""Предел сервиса в минуту для FreeHand: общий счётчик запросов и токенов, очередь и ожидание после отказа.

Счётчик лежит в файле и один на все чаты Mecode, доску и «Команду». Его же ведёт ядро: правила и формат те же, что
в crates/mecode-core/src/pace.rs. Сюда же попал ответ 400 без объяснения: короткий повтор и запись для службы поддержки.
"""
from __future__ import annotations

import json
import os
import re
import time
import uuid
from pathlib import Path

from freehand.runtime import providers
from freehand.runtime.agent import NON_RETRYABLE_CODES, Agent, ModelError, error_detail

MINUTE = 61.0            # минута сервиса и секунда запаса: часы у нас и у него идут не вровень
PATIENCE = 15            # минут подряд ждём отказы: предел в минуту за это время проходит, дальше кончилось что-то другое
PAUSE = 5.0              # первая пауза после отказа без Retry-After, каждая следующая вдвое длиннее, но не больше минуты
BLANKS = 2               # повторов запроса, на который пришёл код 400 без объяснения
BYTES_PER_TOKEN = 5      # пока сервис не назвал токены сам
REMIND = 10              # секунд между напоминаниями окну, что агент ждёт

MINUTELY = re.compile(r'per[ _-]?minute|/min|retry in|try again in', re.I)
SPENT = re.compile(r'quota|billing|credit|balance|payment|insufficient|per[ _-]?day|daily|weekly|monthly|usage[ _]limit', re.I)


def too_often(status, code, body):
    """Отказ из-за частоты. Деньги и дневная квота за минуту не вернутся, поэтому их не ждём. Код 400 — не лимит."""
    if status != 429 or code in NON_RETRYABLE_CODES:
        return False
    return bool(MINUTELY.search(body)) or not SPENT.search(body)


class Gate:
    """Кто и когда отправляет. Место в очереди — запись с временем в будущем."""

    def __init__(self, data=None):
        data = data or {}
        self.file = Path(data['file']) if data.get('file') else None
        self.requests, self.tokens = int(data.get('requests') or 0), int(data.get('tokens') or 0)
        self.leaves = bool(data.get('leaves'))
        self.minute = float(data.get('minute') or MINUTE)
        self.memory = {'hold': 0.0, 'slots': []}

    def _lock(self):
        """Замок рядом со счётчиком. Не дался за две секунды: счётчик не должен мешать работе."""
        self.file.parent.mkdir(parents=True, exist_ok=True)
        handle = open(self.file.with_suffix('.lock'), 'a+b')
        for _ in range(200):
            try:
                if os.name == 'nt':
                    import msvcrt
                    handle.seek(0)
                    msvcrt.locking(handle.fileno(), msvcrt.LK_NBLCK, 1)
                else:
                    import fcntl
                    fcntl.flock(handle, fcntl.LOCK_EX | fcntl.LOCK_NB)
                break
            except OSError:
                time.sleep(.01)
        return handle

    def change(self, work):
        if not self.file:
            return work(self.memory)
        try:
            handle = self._lock()
        except OSError:
            return work(self.memory)
        try:
            try:
                book = json.loads(self.file.read_bytes())
                book = {'hold': float(book['hold']), 'slots': [list(slot) for slot in book['slots']]}
            except (OSError, ValueError, KeyError, TypeError):
                book = {'hold': 0.0, 'slots': []}
            result = work(book)
            try:
                self.file.write_bytes(json.dumps(book).encode())
            except OSError:
                pass
            return result
        finally:
            if os.name == 'nt':
                import msvcrt
                try:
                    handle.seek(0)
                    msvcrt.locking(handle.fileno(), msvcrt.LK_UNLCK, 1)
                except OSError:
                    pass
            handle.close()

    def take(self, slot, tokens):
        """Занимает место и говорит, когда отправлять. Раньше занявших очередь никто не встаёт."""
        def work(book):
            now = time.time()
            at = max(now, book['hold'])
            if not self.requests and not self.tokens:
                return at
            slots = book['slots'] = sorted((s for s in book['slots'] if s[1] > now - self.minute), key=lambda s: s[1])
            if slots:
                at = max(at, slots[-1][1])
            if self.requests and len(slots) >= self.requests:
                at = max(at, slots[len(slots) - self.requests][1] + self.minute)
            if self.tokens:
                # Запрос больше всего предела когда-нибудь тоже должен уйти: ему хватит пустой минуты.
                need, live = min(tokens, self.tokens), [s for s in slots if s[1] > at - self.minute]
                used = sum(s[2] for s in live)
                for _, sent, spent in live:
                    if used + need <= self.tokens:
                        break
                    at = max(at, sent + self.minute)
                    used -= spent
            slots.append([slot, at, tokens])
            return at
        return self.change(work)

    def drop(self, slot):
        self.change(lambda book: book.update(slots=[s for s in book['slots'] if s[0] != slot]))

    def moved(self, slot, at):
        """Пока ждали, сервис отказал соседу: место пора занять заново."""
        def work(book):
            if book['hold'] <= at:
                return False
            book['slots'] = [s for s in book['slots'] if s[0] != slot]
            return True
        return self.change(work)

    def hold(self, until):
        self.change(lambda book: book.update(hold=max(book['hold'], until)))

    def settle(self, slot, tokens):
        def work(book):
            for item in book['slots']:
                if item[0] == slot:
                    item[2] = tokens
        if self.requests or self.tokens:
            self.change(work)


class PacedAgent(Agent):
    """FreeHand, который знает предел сервиса. `tell(until_ms, refused)` сообщает окну, до какого времени ждать."""

    def __init__(self, folder, gate, tell):
        super().__init__(folder)
        self.gate, self.tell = gate, tell
        self._slot, self._counted, self._refused, self._since = '', 0, 0, 0.0
        self._sent = {}                      # размер последнего запроса: по нему сервис найдёт его у себя

    @property
    def _scale(self):
        return self.gate.minute / MINUTE

    def sending(self, body, key, cache_points=None):
        super().sending(body, key, cache_points)
        self._sent = {'model': body.get('model'), 'bytes': len(json.dumps(body)), 'items': len(body.get(key) or [])}
        self._enter(self._counted or self._sent['bytes'] // BYTES_PER_TOKEN)

    def _enter(self, tokens):
        told = None
        while True:
            slot = uuid.uuid4().hex
            at, moved = self.gate.take(slot, tokens), False
            while not moved and (left := at - time.time()) > 0:
                if self.gate.leaves and (left > self.gate.minute or self._refused > 1):
                    self.gate.drop(slot)
                    raise ModelError(429, 'the connection stays at its limit for more than a minute; '
                                          'the spare connection takes over')
                if told is None or time.time() - told > REMIND:
                    self.tell(int(at * 1000), self._refused)
                    told = time.time()
                self._sleep(min(left, 1.0))
                moved = self.gate.moved(slot, at)
            if not moved:
                break
            told = None
        self._slot = slot
        if told is not None:
            self.tell(0, 0)

    def _send_once(self, token, kind):
        blanks = 0
        while True:
            try:
                out = super()._send_once(token, kind)
            except (providers.HTTPStatusError, providers.StreamFailure) as exc:
                status, body = getattr(exc, 'status', 429 if getattr(exc, 'code', None) in ('rate_limit_exceeded', 'rate_limit_error') else 0), exc.body or ''
                if status == 400 and not body.strip():
                    self.journal('unexplained_refusal', status=400, request_id=exc.request_id, **self._sent)
                    self.log(self._unexplained(exc.request_id))
                    if blanks >= BLANKS:
                        # Эта строка попадёт в журнал запусков и на карточку «Команды».
                        raise ModelError(400, json.dumps({'error': {'message': self._unexplained(exc.request_id)}})) from None
                    blanks += 1
                    self._sleep(2.0 * blanks * self._scale)
                    continue
                if too_often(status, ModelError(status, body).code, body) and self._wait_out(exc.retry_after):
                    continue
                if status == 429:            # кончилось не на минуту: повторять сам FreeHand такое не должен
                    raise ModelError(429, body) from None
                raise
            usage = out.get('usage') or {}
            details = usage.get('input_tokens_details') or {}
            # Прочитанное из кэша в минутный предел не входит: сервисы считают только новое.
            fresh = max(0, int(usage.get('input_tokens') or 0) - int(details.get('cached_tokens') or 0))
            self._counted, self._refused = max(1, fresh + int(usage.get('output_tokens') or 0)), 0
            self.gate.settle(self._slot, self._counted)
            return out

    def _wait_out(self, retry_after):
        """Ставит паузу всем, кто делит лимит. `False` — ждать дальше незачем, это уже не предел в минуту."""
        now = time.time()
        if not self._refused:
            self._since = now
        self._refused += 1
        pause = retry_after if retry_after is not None else min(PAUSE * 2 ** min(self._refused - 1, 6), 60.0) * self._scale
        if now + pause - self._since > PATIENCE * self.gate.minute:
            return False
        self.gate.hold(now + pause)
        return True

    def _unexplained(self, request_id):
        return (f'the service refused the request and gave no reason. Model: {self._sent.get("model")}, '
                f'request size: {self._sent.get("bytes")} bytes, messages: {self._sent.get("items")}, '
                f'request id: {request_id or "not sent by the service"}')
