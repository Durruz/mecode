"""Файл из нового чата остаётся со своим черновиком, а сообщение уходит туда, где его писали."""
import browser_smoke
from shtab_smoke import wait_for

FILES = "() => Object.fromEntries([...pendingFiles].filter(([, v]) => v.length).map(([k, v]) => [String(k), v.map(x => x.file.name)]))"


def check(page, folder, _url):
    errors = []
    page.on("pageerror", lambda error: errors.append(str(error)[:300]))
    page.set_default_timeout(8000)
    wait_for(page, "typeof connected !== 'undefined' && connected")
    page.locator("#setup-wizard").get_by_text("Пропустить", exact=True).click()
    draft = page.locator("#draft")
    paper = folder / "один.txt"
    paper.write_text("1", encoding="utf8")
    first = page.evaluate("f => createQuickChat(f)", str(folder))

    def new_chat():
        page.locator("#new-room").click()
        wait_for(page, "() => activeId === null && !creatingRoom")

    def attach(path):
        with page.expect_file_chooser() as chooser:
            page.evaluate("document.querySelector('#attach-files').click()")
        chooser.value.set_files(str(path))
        wait_for(page, "name => pendingFiles.get(activeId)?.some(x => x.file.name === name)", path.name)

    # Черновик без файла ведёт себя как раньше: «Новый чат» возвращает к нему.
    new_chat()
    draft.fill("только текст")
    page.evaluate("id => selectRoom(id)", first)
    new_chat()
    assert draft.input_value() == "только текст"

    # Файл из первого нового чата не переходит ни в соседний чат, ни в следующий новый.
    draft.fill("разбери файл")
    attach(paper)
    page.evaluate("id => selectRoom(id)", first)
    assert draft.input_value() == "" and page.evaluate("() => !pendingFiles.get(activeId)?.length")
    new_chat()
    assert draft.input_value() == "", draft.input_value()
    files = page.evaluate(FILES)
    assert list(files.values()) == [["один.txt"]] and "null" not in files and first not in files, files
    kept = next(iter(files))

    # Тот черновик виден в списке слева и открывается целиком, в той же папке.
    assert page.evaluate("id => isListedRoom(rooms.get(id))", kept)
    page.evaluate("id => selectRoom(id)", kept)
    assert draft.input_value() == "разбери файл"
    assert page.evaluate("id => rooms.get(id).workspace", kept) == page.evaluate("id => rooms.get(id).workspace", first)

    # Второй новый чат подряд, не уходя с первого.
    new_chat()
    other = folder / "два.txt"
    other.write_text("2", encoding="utf8")
    attach(other)
    new_chat()
    files = page.evaluate(FILES)
    assert sorted(sum(files.values(), [])) == ["два.txt", "один.txt"] and len(files) == 2 and "null" not in files, files

    # Пока новый чат создаётся, человек ушёл в другой: сообщение всё равно уходит в новый.
    draft.fill("письмо в новый чат")
    page.evaluate("id => { composer.requestSubmit(); selectRoom(id); }", first)
    wait_for(page, """async () => {
      for (const id of rooms.keys()) {
        const page = await request(roomPath(id, '/messages'));
        if (JSON.stringify(page).includes('письмо в новый чат')) { window.__got = id; return true; }
      }
      return false;
    }""")
    assert page.evaluate("window.__got") not in (first, kept), "сообщение ушло в чужой чат"
    assert not errors, errors
    print("Прошло: у каждого нового чата с файлом свой черновик, сообщение уходит по адресу")


browser_smoke.check = check
if __name__ == "__main__":
    browser_smoke.run()
