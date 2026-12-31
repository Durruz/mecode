"use strict";

// «Как работает доска»: короткое объяснение с живой схемой. Первый раз открывается само, потом по кнопке «?».
const canvasGuide = (() => {
  const key = "mecode.canvas.guide";
  const steps = [
    [tr("Положите чаты рядом"), tr("Кнопка «Чат» внизу создаёт новый, готовый можно перетащить из списка слева. Пишите прямо в окне: это обычный чат, со своим агентом, моделью, доступом и режимом.")],
    [tr("Соедините их проводом"), tr("Потяните за точку на любой стороне окна к другому чату. Обведёте линию вокруг соседей — такой она и останется.")],
    [tr("Напишите во второй чат"), tr("Вместе с вашим сообщением его агент получит последний ответ из первого. Щёлкните по проводу и включите «Ждать ответа»: сообщение подождёт, пока сосед не закончит. Напишите там же задание, и чат начнёт сам. Дважды одно и то же не отправляется.")],
    [tr("Спросите всех сразу"), tr("Обведите окна с зажатым Shift и нажмите «Обсудить вместе». Появится общий чат, где агенты знают ответы из всех выбранных окон.")]
  ];
  const keys = [
    [tr("Двигать холст"), tr("потянуть за пустое место")],
    [tr("Менять масштаб"), tr("колесо мыши")],
    [tr("Листать чат"), tr("щёлкнуть в окно, потом колесо")],
    [tr("Развернуть окно"), tr("кнопка в углу или двойной щелчок по заголовку")],
    [tr("Свернуть обратно"), "Esc"],
    [tr("Показать все окна"), "1"],
    [tr("Согнуть линию"), tr("потянуть за неё")],
    [tr("Отменить"), "Ctrl+Z"]
  ];

  // Два чата и провод: свет уносит ответ первого агента, и второй отвечает уже с ним.
  function scene() {
    const box = node("div", "cg-scene"), arc = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    box.setAttribute("aria-hidden", "true");
    const card = (agent, cls, ...lines) => {
      const element = node("div", "cg-card " + cls), head = node("strong", "", names[agent] || agent);
      head.prepend(node("i"));
      element.append(head, ...lines.map(([text, kind]) => node("p", kind, text)));
      return element;
    };
    arc.setAttribute("viewBox", "0 0 300 60");
    arc.innerHTML = '<path class="cg-glow" d="M40 58C40 14 90 10 150 10s110 4 110 48"/><path d="M40 58C40 14 90 10 150 10s110 4 110 48"/><circle r="4.5"/>';
    box.append(arc, card("claude", "is-first", [tr("Кольца готовы, код в rings.js")]),
      card("codex", "is-second", [tr("Добавь тень"), "cg-me"], [tr("Вижу rings.js, добавляю тень"), "cg-answer"]));
    return box;
  }

  function open(done) {
    localStorage.setItem(key, "true");
    const box = node("dialog", "canvas-guide"), title = node("h2", "", tr("Как работает доска")), list = node("ol"), table = node("dl");
    title.id = "canvas-guide-title";
    box.setAttribute("aria-labelledby", title.id);
    for (const [name, text] of steps) {
      const item = node("li"), body = node("div");
      body.append(node("strong", "", name), node("p", "", text));
      item.append(body);
      list.append(item);
    }
    for (const [name, how] of keys) {
      const row = node("div");
      row.append(node("dt", "", name), node("dd", "", ""));
      row.lastChild.append(/^[\w+ ]+$/.test(how) ? node("kbd", "", how) : how);
      table.append(row);
    }
    const close = settingsButton(tr("Понятно"), () => box.close(), "send");
    const more = node("p", "cg-more", tr("Заметку и сайт тоже можно подключить проводом: агент получит текст заметки или адрес страницы."));
    const head = node("header"), body = node("div", "cg-body"), foot = node("footer");
    head.append(title, closeButton(() => box.close()));
    body.append(node("p", "cg-lead", tr("Здесь на одном холсте лежат живые чаты, заметки и сайты. Провод передаёт работу от одного агента другому.")), scene(), list, more, table);
    foot.append(node("span", "", tr("Открыть снова: кнопка «?» внизу")), close);
    box.append(head, body, foot);
    box.addEventListener("click", event => { if (event.target === box) box.close(); });
    box.addEventListener("close", () => { box.remove(); done?.(); });
    document.body.append(box);
    box.showModal();
    close.focus();
  }

  return {open, seen: () => localStorage.getItem(key) === "true"};
})();
