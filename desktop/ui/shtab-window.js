"use strict";
// Отдельное окно «Штаба». Клиент сам держит WebSocket, а выбор чата и сайта передаёт
// в главное окно проверенными командами: сами сайты и чаты остаются в главном.
(() => {
  const root = document.getElementById("shtab-panel");
  const cloudIds = {dot: true, duet: true};
  const invoke = (name, args) => {
    const call = window.__TAURI__?.core?.invoke;
    return call ? Promise.resolve(call(name, args)) : Promise.reject(new Error(tr("Не удалось открыть Штаб")));
  };
  const say = error => {
    const raw = String(error?.message || error || "");
    return typeof errorText === "function" ? errorText(error) : raw || tr("Не удалось обновить Штаб");
  };
  let snapshot = null, pendingError = "", client = null, component = null;
  let providers = [];
  let sleeping = false;
  const report = error => {
    const text = say(error);
    if (component) component.showError(text);
    else pendingError = text;
  };
  if (!root || typeof window.createShtabClient !== "function" || typeof window.mountShtab !== "function") {
    if (root) root.textContent = tr("Не удалось открыть Штаб");
    return;
  }
  client = window.createShtabClient({
    standalone: true,
    onProviders: next => {
      providers = next;
      component?.refreshProviders?.();
    },
    onSnapshot: next => {
      snapshot = next;
      if (component) component.render(next);
    },
    onError: error => report(error),
  });
  const leave = () => {
    component?.setVisible?.(false);
    client?.hide?.();
    return invoke("return_shtab");
  };
  const openRoom = (roomId, files = false) => {
    if (typeof roomId !== "string" || !roomId || roomId.length > 200) return;
    invoke("shtab_open_room", files ? {roomId, files} : {roomId}).catch(report);
  };
  const openCloud = id => {
    if (!Object.hasOwn(cloudIds, id) && !snapshot?.shared?.profiles?.some(p=>p.id===id)) return;
    invoke("shtab_open_cloud", {id}).catch(report);
  };
  component = window.mountShtab(root, {
    mode: "window",
    talkAgents: () => providers,
    action: command => client.action(command),
    hooks: args=>invoke("shtab_hooks",args),
    calendar: args=>invoke("shtab_calendar",args),
    mail: letter=>invoke("shtab_mail",letter),
    publicAddress: async () => {
      const status = await invoke("phone_status");
      return status?.agents ? status.url : null;
    },
    oauth: args => invoke("shtab_oauth", args),
    openAddress: on => invoke("phone_agents",{on}),
    forget: (id,erase) => invoke("cloud_forget",{id,erase}),
    save: tasks => client?.save?.(tasks),
    reply: (roomId, text) => client?.reply?.(roomId, text),
    openRoom,
    openFiles: roomId => openRoom(roomId, true),
    openCloud,
    openDrive: () => invoke("settings_open_url", {url: "https://drive.google.com/"}),
    drive: args => invoke("shtab_drive", args),
    detach: () => {},
    attach: () => { leave().catch(report); },
    close: () => { leave().catch(report); },
  });
  component?.setVisible?.(true);
  if (snapshot) component?.render?.(snapshot);
  if (pendingError) component?.showError?.(pendingError);
  client?.show?.();
  // WebView2 не сообщает document.hidden при сворачивании окна: тот же сигнал приходит из Rust.
  const sleep = () => {
    if (sleeping) return;
    sleeping = true;
    client?.hide?.();
  };
  const wake = () => {
    if (!sleeping) return;
    sleeping = false;
    client?.show?.();
  };
  document.addEventListener("visibilitychange", () => document.hidden ? sleep() : wake());
  window.addEventListener("mecode-window-minimized", sleep);
  window.addEventListener("mecode-window-restored", wake);
  window.mecodeShtabWindow = {
    openRoom, openCloud,
    returnToMain: () => leave(),
    isShown: () => true,
  };
})();
