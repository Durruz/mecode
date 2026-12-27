require('./window-context.js');
const {test} = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");
const read = file => fs.readFileSync(path.join(__dirname, "../ui", file), "utf8");

test("Orbit follows system changes without rewriting preferences", () => {
  const source = read("settings-bb.js");
  const root = {dataset: {}, style: {}};
  const prefs = Object.freeze({colorMode: "system", palette: "nord"});
  for (const [design, light, expected] of [
    ["orbit", true, "light"], ["orbit", false, "dark"],
    ["studio", true, "dark"], ["paper", false, "light"], ["classic", true, "light"]
  ]) {
    vm.runInNewContext(source.slice(source.indexOf("function applyColorMode()"),
      source.indexOf("function applyBbPreferences()")) + "applyColorMode()", {
      document: {documentElement: root}, window: {matchMedia: () => ({matches: light})},
      savedDesign: () => design, settingsPreferences: prefs, applyFavicon() {}
    });
    assert.equal(root.dataset.mode, expected);
    assert.equal(root.style.colorScheme, expected);
    assert.equal(root.dataset.palette, design === "classic" ? "nord" : "default");
  }
});

function luminance(hex) {
  const rgb = hex.length === 3 ? [...hex].map(c => c+c) : hex.match(/../g);
  return rgb.reduce((sum, channel, index) => {
    const c = parseInt(channel, 16) / 255;
    return sum + [0.2126, 0.7152, 0.0722][index] *
      (c <= 0.04045 ? c/12.92 : ((c+0.055)/1.055)**2.4);
  }, 0);
}
test("Orbit text contrast stays at least 4.5:1", () => {
  const themes = read("orbit.css").split(":root[data-design=orbit][data-mode").slice(1);
  assert.equal(themes.length, 2);
  for (const theme of themes) {
    const colors = Object.fromEntries([...theme.split("}")[0].matchAll(/--([\w-]+):\s*#([\da-f]+)/gi)]
      .map(([,name,hex]) => [name,luminance(hex)]));
    for (const bg of ["page","panel","raised","hover","accent"]) {
      for (const fg of bg === "accent" ? ["accent-ink"] : ["text","body","muted","accent"]) {
        const [low,high] = [colors[fg],colors[bg]].sort((a,b) => a-b);
        assert.ok((high+.05)/(low+.05) >= 4.5, fg + " on " + bg);
      }
    }
  }
});
