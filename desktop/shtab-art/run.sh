#!/bin/bash
# Все рендеры подряд. PY — Python 3.13 с модулем bpy 5.2.
export PYTHONUTF8=1; cd "$(dirname "$0")"; PY="${PY:-python}"; F="Error:|Traceback|готово|маска"
("$PY" room.py day 2>&1 | grep -E "$F"; "$PY" room.py night 2>&1 | grep -E "$F"; echo "готово комната") &
("$PY" room.py mask 2>&1 | grep -E "$F"; "$PY" cat.py 2>&1 | grep -E "$F") &
("$PY" who.py front 2>&1 | grep -E "$F"; "$PY" who.py sheet dot1 dot2 dot3 dot4 dot5 dot6 2>&1 | grep -E "$F") &
("$PY" who.py sheet dot7 dot8 dot9 dot10 duet1 duet2 duet3 2>&1 | grep -E "$F") &
("$PY" who.py sheet duet4 duet5 key1 key2 key3 key4 key5 2>&1 | grep -E "$F") &
wait; echo "всё"
