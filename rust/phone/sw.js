// Service worker for mobile web notifications and tapping a notification to open its chat.
self.addEventListener("install", () => {
  self.skipWaiting();
});

self.addEventListener("activate", (event) => {
  event.waitUntil(self.clients.claim());
});

self.addEventListener("push", (event) => {
  const { threadId, tag, open, title, body, count } = event.data.json();
  const notification = self.registration.showNotification(title || "Slop Factory", {
    body,
    tag: tag || threadId,
    data: { threadId, open },
    icon: "/phone/icon-192.png",
    badge: "/phone/icon-192.png",
  });
  const badge = self.navigator.setAppBadge?.(count)?.catch(() => {});
  event.waitUntil(Promise.all([notification, badge]));
});

self.addEventListener("notificationclick", (event) => {
  event.notification.close();
  const { threadId, open } = event.notification.data ?? {};
  event.waitUntil(
    self.clients.matchAll({ type: "window", includeUncontrolled: true }).then((clients) => {
      const target = clients.find((client) => "focus" in client && new URL(client.url).pathname === "/");
      if (target) {
        if (threadId) target.postMessage({ type: "openThread", threadId });
        else if (open === "usage") target.postMessage({ type: "openUsage" });
        return target.focus();
      }
      const url = threadId ? `/?thread=${encodeURIComponent(threadId)}` : open === "usage" ? "/?usage=1" : "/";
      return self.clients.openWindow?.(url);
    }),
  );
});
