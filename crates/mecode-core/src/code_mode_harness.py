# Обёртка Code Mode: выполняет короткую программу пользователя с белым списком операций
# чтения внутри папки проекта. Сеть отключена, количество подзапросов ограничено.
# Задание приходит JSON-ом на stdin, итог — одним JSON в stdout.
#
# ВАЖНО: это НЕ песочница. Фильтры ниже пресекают случайное и простейшее дурное
# (например, read_file.__globals__), но не сдерживают враждебный код — ограничить его
# может только изоляция на уровне ОС. Запуск здесь без подтверждения отклоняется ядром.
import ast
import fnmatch
import io
import json
import os
import re
import sys
import traceback

req = json.load(sys.stdin)
PROGRAM = req["program"]
OPS = set(req["ops"])
WORKSPACE = os.path.realpath(req["workspace"])
MAX_SUB = int(req["max_subqueries"])

STATE = {"sub": 0, "used": []}


def check_op(name):
    if name not in OPS:
        raise PermissionError("операция %s не разрешена в этом вызове Code Mode" % name)
    STATE["sub"] += 1
    if STATE["sub"] > MAX_SUB:
        raise RuntimeError("исчерпан лимит подзапросов Code Mode (%d)" % MAX_SUB)
    if name not in STATE["used"]:
        STATE["used"].append(name)


def resolve(p):
    path = os.path.realpath(os.path.join(WORKSPACE, str(p)))
    root = os.path.normcase(WORKSPACE)
    candidate = os.path.normcase(path)
    if candidate != root and not candidate.startswith(root.rstrip(os.sep) + os.sep):
        raise PermissionError("выход за пределы папки проекта запрещён: %s" % p)
    return path


def list_files(path=".", pattern="*"):
    """Имена файлов в папке (рекурсивно), отфильтрованные шаблоном."""
    check_op("list_files")
    root = resolve(path)
    out = []
    for base, dirs, files in os.walk(root):
        dirs.sort()
        for f in sorted(files):
            full = os.path.join(base, f)
            rel = os.path.relpath(full, WORKSPACE).replace("\\", "/")
            try:
                resolve(full)
            except PermissionError:
                continue
            if fnmatch.fnmatch(f, pattern) or fnmatch.fnmatch(rel, pattern):
                out.append(rel)
            if len(out) >= 500:
                return out
    return out


def read_file(path, start=None, end=None):
    """Текст файла (или строки start..end, 1-based)."""
    check_op("read_file")
    with io.open(resolve(path), "r", encoding="utf-8", errors="replace") as fh:
        lines = fh.readlines()
    s = 0 if start is None else max(0, int(start) - 1)
    e = len(lines) if end is None else min(len(lines), int(end))
    text = "".join(lines[s:e])
    return text if len(text) <= 200000 else text[:200000] + "\n…(фрагмент обрезан)"


def search(pattern, path=".", glob=None, max_hits=200):
    """Поиск регулярного выражения по файлам: список записей {file, line, text}."""
    check_op("search")
    root = resolve(path)
    rx = re.compile(pattern)
    out = []
    for base, dirs, files in os.walk(root):
        dirs.sort()
        for f in sorted(files):
            full = os.path.join(base, f)
            rel = os.path.relpath(full, WORKSPACE).replace("\\", "/")
            if glob and not (fnmatch.fnmatch(f, glob) or fnmatch.fnmatch(rel, glob)):
                continue
            try:
                fh = io.open(resolve(full), "r", encoding="utf-8", errors="replace")
            except OSError:
                continue
            with fh:
                for n, line in enumerate(fh, 1):
                    if rx.search(line):
                        out.append({"file": rel, "line": n, "text": line.rstrip()[:300]})
                        if len(out) >= max_hits:
                            return out
    return out


def count_lines(path):
    """Число строк в файле."""
    check_op("count_lines")
    with io.open(resolve(path), "r", encoding="utf-8", errors="replace") as fh:
        return sum(1 for _ in fh)


# Сеть в первой поставке выключена.
import socket


def _no_net(*args, **kwargs):
    raise RuntimeError("сеть в Code Mode отключена")


socket.socket = _no_net
socket.create_connection = _no_net
socket.getaddrinfo = _no_net

captured = io.StringIO()
old_stdout, old_stderr = sys.stdout, sys.stderr
sys.stdout = captured
sys.stderr = captured
status, error, result = "ok", None, None
# Безопасные встроенные: без open и __import__ программа не обойдёт белый список
# и не получит прямой доступ к файлам, процессам или сети.
_SAFE_MODULES = {"math", "re", "json", "collections", "itertools", "functools", "datetime"}


def _safe_import(name, *args, **kwargs):
    root = name.split(".")[0]
    if root not in _SAFE_MODULES:
        raise ImportError("импорт %s запрещён в Code Mode" % name)
    return __import__(name, *args, **kwargs)


_SAFE_BUILTINS = {}
# Без getattr/setattr/type/object/super нельзя добраться до внутренностей объектов
# (классов, функций, исключений) и глобалов обёртки.
for _name in (
    "abs", "all", "any", "bool", "bytes", "callable", "chr", "dict", "divmod",
    "enumerate", "filter", "float", "frozenset", "hash", "hex", "id", "int",
    "isinstance", "issubclass", "iter", "len", "list", "map", "max", "min", "next",
    "oct", "ord", "pow", "print", "range", "repr", "reversed", "round", "set",
    "slice", "sorted", "str", "sum", "tuple", "zip", "ValueError", "KeyError",
    "IndexError", "TypeError", "RuntimeError", "PermissionError", "ImportError",
    "StopIteration", "Exception", "BaseException",
):
    _fn = getattr(__builtins__, _name, None)
    if _fn is None and isinstance(__builtins__, dict):
        _fn = __builtins__.get(_name)
    if _fn is not None:
        _SAFE_BUILTINS[_name] = _fn
_SAFE_BUILTINS["__import__"] = _safe_import

def _check_no_dunders(tree):
    """Имена и атрибуты с двойным подчёркиванием запрещены: через них программа доходит
    до глобалов обёртки (read_file.__globals__) и внутренностей интерпретатора."""
    suspects = []
    for node in ast.walk(tree):
        if isinstance(node, ast.Attribute):
            suspects.append(node.attr)
        elif isinstance(node, ast.Name):
            suspects.append(node.id)
        elif isinstance(node, ast.arg):
            suspects.append(node.arg)
        elif isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
            suspects.append(node.name)
        elif isinstance(node, ast.keyword) and node.arg:
            suspects.append(node.arg)
        elif isinstance(node, ast.alias):
            suspects.append(node.name.split(".")[0])
            if node.asname:
                suspects.append(node.asname)
        elif isinstance(node, (ast.Global, ast.Nonlocal)):
            suspects.extend(node.names)
    for name in suspects:
        if name.startswith("__") and name.endswith("__"):
            raise PermissionError("имена с двойным подчёркиванием запрещены в Code Mode: %s" % name)


try:
    tree = ast.parse(PROGRAM, "<code-mode>")
    _check_no_dunders(tree)
    scope = {
        "__builtins__": _SAFE_BUILTINS,
        "list_files": list_files,
        "read_file": read_file,
        "search": search,
        "count_lines": count_lines,
        "result": None,
        "__name__": "__main__",
    }
    exec(compile(tree, "<code-mode>", "exec"), scope)
    result = scope.get("result")
except BaseException as exc:  # noqa: BLE001 - итог уходит пользователю
    status = "error"
    error = "%s: %s" % (type(exc).__name__, exc)
finally:
    sys.stdout, sys.stderr = old_stdout, old_stderr

text = captured.getvalue()
if result is not None:
    extra = str(result)
    text = text + ("\n" if text and not text.endswith("\n") else "") + extra

print(json.dumps(
    {"status": status, "error": error, "output": text, "used_ops": STATE["used"], "subqueries": STATE["sub"]},
    ensure_ascii=False,
))
