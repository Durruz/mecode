// WebView2 выполняет скрипты окна и во вложенных фреймах, в том числе на чужих сайтах.
// Ключи локального API получает только главное окно с интерфейсом Mecode.
(api, keys, room) => {
  window.MECODE_API = api;
  window.MECODE_OPEN_ROOM = room;
  const own = ["http://tauri.localhost", "https://tauri.localhost", "tauri://localhost"];
  if (window === window.top && own.includes(location.origin)) window.MECODE_KEYS = keys;
}
