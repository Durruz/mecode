"use strict";
// Подсказки над полем ввода: команды по «/» и агенты по «@». Одинаковы в главном чате и в панелях рядом.
class SuggestionList {
  options = [];
  index = 0;
  // `changed` сохраняет черновик, `submit` отправляет набранное.
  constructor({ input, list, form, changed, submit }) {
    Object.assign(this, { input, list, form, changed, submit });
    input.setAttribute("aria-autocomplete", "list");
    input.setAttribute("aria-controls", list.id);
    const bounds = new ResizeObserver(() => this.fit());
    bounds.observe(input.closest(".conversation"));
    bounds.observe(form);
    input.addEventListener("input", () => this.render(true));
    input.addEventListener("click", () => this.render(true));
    input.addEventListener("blur", () => this.close());
  }

  mention() {
    const before = this.input.value.slice(0, this.input.selectionStart);
    const match = /(?:^|\s)(@[a-z\d_]*)$/i.exec(before);
    return match ? { start: before.length - match[1].length, token: match[1].toLowerCase() } : null;
  }

  close() {
    this.options = [];
    this.list.hidden = true;
    this.input.removeAttribute("aria-activedescendant");
  }

  // Команду без обязательного текста Enter и щелчок выполняют сразу, Tab только дописывает.
  accept({ command, token }, run) {
    const { input } = this;
    const ready = command && run && !command.needs;
    if (command) input.value = token + (ready ? "" : " ");
    else {
      const match = this.mention();
      if (!match) return;
      const remainder = /^[a-z\d_]*/i.exec(input.value.slice(input.selectionStart))[0];
      input.setRangeText(token + " ", match.start, input.selectionStart + remainder.length, "end");
    }
    this.close();
    this.changed();
    input.focus();
    if (ready) this.submit();
  }

  // Клавиши, пока список открыт. true — событие обработано.
  key(event) {
    if (event.isComposing || !this.options.length) return false;
    const chosen = this.options[this.index];
    // Имя уже набрано целиком: дополнять нечего, Enter отправляет сообщение.
    if (event.key === "Enter" && !chosen.command && chosen.token === this.mention()?.token) {
      this.close();
      return false;
    }
    if (["ArrowUp", "ArrowDown"].includes(event.key)) {
      this.index = (this.index + (event.key === "ArrowUp" ? -1 : 1) + this.options.length) % this.options.length;
      this.render();
    } else if (!event.shiftKey && !event.ctrlKey && ["Tab", "Enter"].includes(event.key)) {
      this.accept(chosen, event.key === "Enter");
    } else if (event.key === "Escape") this.close();
    else return false;
    event.preventDefault();
    return true;
  }

  fit() {
    const { list } = this;
    if (list.hidden) return;
    // DOMRect is measured after interface zoom; max-height is in local CSS pixels.
    const pane = this.input.closest(".conversation").getBoundingClientRect();
    const scale = list.currentCSSZoom || parseFloat(getComputedStyle(document.documentElement).zoom) || 1;
    const anchor = this.form.getBoundingClientRect().top;
    const visibleTop = Math.max(0, pane.top);
    const visibleBottom = Math.min(innerHeight, pane.bottom);
    // On a very short window the routing bar can leave less than a single option
    // above the whole form. Anchor above the textarea instead, never over the typed text.
    const target = (anchor - visibleTop) / scale < 70 ? this.input.getBoundingClientRect().top : anchor;
    const lift = (anchor - Math.min(target, visibleBottom)) / scale;
    list.style.marginBottom = lift + "px";
    const available = (anchor - visibleTop) / scale - lift - 14;
    list.style.maxHeight = Math.max(0, Math.min(480, available)) + "px";
    const selected = list.children[this.index];
    if (!selected) return;
    const top = selected.offsetTop;
    const bottom = top + selected.offsetHeight;
    if (top < list.scrollTop) list.scrollTop = top;
    else if (bottom > list.scrollTop + list.clientHeight) list.scrollTop = bottom - list.clientHeight;
  }

  render(reset = false) {
    const { input, list } = this;
    const mention = this.mention();
    const available = mentions.filter(({ token }) => !(token.slice(1) in disabledAgentMap));
    available.push(...acpProfiles.filter((profile) => profile.enabled)
      .map(({ alias, name }) => ({ token: `@${alias}`, label: name })));
    const commands = commandOptions(input.value, input.selectionStart);
    this.options = commands || (mention ? available.filter(({ token }) => token.startsWith(mention.token)) : []);
    if (!this.options.length) return this.close();
    if (reset || this.index >= this.options.length) this.index = 0;
    list.replaceChildren();
    list.classList.toggle("is-commands", Boolean(commands));
    list.setAttribute("aria-label", commands ? tr("Команды") : tr("Упоминания"));
    const prefix = list.id.replace("mention-list", "mention-option");
    this.options.forEach((entry, index) => {
      const { token, label, hint } = entry;
      const option = node("div", "mention-option");
      option.id = `${prefix}-${index}`;
      option.setAttribute("role", "option");
      option.setAttribute("aria-selected", String(index === this.index));
      const code = node("code", "", token);
      if (hint) code.append(node("i", "", ` ${hint}`));
      option.append(code, node("span", "", label));
      option.addEventListener("pointerdown", (event) => event.preventDefault());
      option.addEventListener("click", () => this.accept(entry, true));
      list.append(option);
    });
    list.hidden = false;
    this.fit();
    input.setAttribute("aria-activedescendant", `${prefix}-${this.index}`);
  }
}
