"use strict";
// Полоса «агент управляет компьютером»: что показать, присылает приложение (desktop/src/computer.rs).
const stop = document.getElementById("stop");
window.showComputer = ({title, room, stop: label}) => {
  document.getElementById("title").textContent = title;
  document.getElementById("room").textContent = room;
  stop.textContent = label;
};
stop.addEventListener("click", async () => {
  stop.disabled = true;
  try { await window.__TAURI__.core.invoke("computer_stop"); }
  finally { stop.disabled = false; }
});
if (window.MECODE_COMPUTER) window.showComputer(window.MECODE_COMPUTER);
