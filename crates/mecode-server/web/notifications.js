"use strict";

self.addEventListener("notificationclick", (event) => {
  event.notification.close();
  event.waitUntil((async () => {
    const windows = await self.clients.matchAll({ type: "window" });
    const chat = windows.find((client) => client.url === self.location.origin + "/");
    if (chat) await chat.focus();
    else await self.clients.openWindow("/");
  })());
});
