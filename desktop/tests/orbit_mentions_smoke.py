"""Verify the @ menu in the packaged WebView2 using a disposable profile.

Run from the repo root: python desktop/tests/orbit_mentions_smoke.py
No external agent is contacted. The large profile list and transcript exist only
in this test window's memory.
"""
import browser_smoke

VISIBLE = """() => {
    const list = $('mention-list'), option = $(draft.getAttribute('aria-activedescendant'));
    if (!option) return false;
    const r = option.getBoundingClientRect(), l = list.getBoundingClientRect();
    const p = draft.closest('.conversation').getBoundingClientRect();
    const hit = y => option.contains(document.elementFromPoint(r.left + 4, y));
    return l.top >= Math.max(0, p.top) - 1
        && l.bottom <= Math.min(innerHeight, p.bottom, draft.getBoundingClientRect().top) + 1
        && l.left >= Math.max(0, p.left) - 1 && l.right <= Math.min(innerWidth, p.right) + 1
        && r.top >= l.top - 1 && r.bottom <= l.bottom + 1
        && hit(r.top + 4) && hit(r.bottom - 4);
}"""


def check(page, folder, _url):
    page.set_default_timeout(12000)

    def wait(expr):
        for _ in range(120):
            if page.evaluate(expr):
                return
            page.wait_for_timeout(100)
        raise AssertionError(expr)

    def check_options():
        box = page.locator("#draft")
        box.fill("@audit")
        listing = page.locator("#mention-list")
        listing.wait_for()
        assert listing.get_by_role("option").count() == 48
        for key, token in [("ArrowUp", "@audit47"), ("ArrowDown", "@audit00"), ("ArrowDown", "@audit01")]:
            box.press(key)
            assert listing.locator('[aria-selected="true"] code').inner_text() == token
            assert page.evaluate(VISIBLE), f"Selected item {token} is not entirely visible and clickable"
        box.press("Enter")
        assert box.input_value() == "@audit01 " and listing.is_hidden()
        box.fill("@audit")
        box.press("Escape")
        assert box.input_value() == "@audit" and listing.is_hidden()
        box.fill("@au")
        listing.get_by_role("option").first.click()
        assert box.input_value() == "@audit00 "
        box.fill("")

    def profiles_and_transcript():
        page.evaluate("""() => {
            acpProfiles = Array.from({length: 48}, (_, i) => ({
                enabled: true, alias: 'audit' + String(i).padStart(2, '0'), name: 'Test ' + i
            }));
            // A real populated conversation keeps the composer at the bottom, unlike a welcome screen.
            const rows = messagesFor(activeId);
            for (let i=1; i<=35; ++i) rows.set(i, {room_id: activeId, seq: i,
                text: 'Message ' + i, author: 'user', kind: 'chat', ts: new Date().toISOString()});
            renderFeed(true);
        }""")
        assert page.locator("#feed article").count() > 0

    page.locator("#chat-mode").wait_for(state="attached")
    wait("typeof connected !== 'undefined' && connected")
    page.locator("#setup-wizard").get_by_text("Пропустить", exact=True).click()
    page.evaluate("chooseDesign('orbit')")
    page.evaluate("folder => createQuickChat(folder)", str(folder))
    wait("!!activeId && !historyRequest")
    profiles_and_transcript()
    for scale in (100, 125, 150):
        page.evaluate("""scale => {
            localStorage.setItem('mecode.display.scale', String(scale));
            applyDisplayOptions();
        }""", scale)
        for width, height in [(1280, 720), (390, 640), (640, 390), (470, 520), (860, 900)]:
            page.set_viewport_size({"width": width, "height": height})
            check_options()
            print(f"PASS @ / {width} x {height} / {scale}%", flush=True)
    page.evaluate("""() => { localStorage.setItem('mecode.display.scale','100'); applyDisplayOptions(); }""")
    # The extra pane has a simpler composer; exercise the full @ picker in the primary pane.
    page.evaluate("document.getElementById('split-toggle').click()")
    wait("splitChat.id && !splitChat.pending")
    profiles_and_transcript()
    wait("document.getElementById('split-chat').getBoundingClientRect().top >= document.querySelector('main').getBoundingClientRect().bottom - 1")
    check_options()
    print("PASS @ in the upper of two stacked panes", flush=True)


if __name__ == "__main__":
    browser_smoke.check = check
    browser_smoke.run()
