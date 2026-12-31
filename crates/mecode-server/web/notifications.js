"use strict";

self.addEventListener("push", (event) => {
  event.waitUntil(self.registration.showNotification("Mecode", {
    body: "Агент ответил в чате.",
    tag: "mecode-reply",
  }));
});

self.addEventListener("notificationclick", (event) => {
  event.notification.close();
  event.waitUntil((async () => {
    const windows = await self.clients.matchAll({ type: "window" });
    const chat = windows.find((client) => client.url.split("#")[0] === self.location.origin + "/");
    const room=event.notification.data?.room;
    const url=room?`/#${encodeURIComponent(room)}`:'/';
    if (chat) {
      if(room)await chat.navigate(url);
      await chat.focus();
    } else await self.clients.openWindow(url);
  })());
});
