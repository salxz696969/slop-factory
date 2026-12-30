// Service worker for mobile web notifications and tapping a notification to open its chat.
self.addEventListener("install", () => {
  self.skipWaiting();
});

self.addEventListener("activate", (event) => {
  event.waitUntil(self.clients.claim());
});

self.addEventListener("push", (event) => {
  const { threadId, title, body, count } = event.data.json();
  const notification = self.registration.showNotification(title || "Slop Factory", {
    body,
    tag: threadId,
    data: { threadId },
    icon: "/phone/icon-192.png",
    badge: "/phone/icon-192.png",
  });
  const badge = self.navigator.setAppBadge?.(count)?.catch(() => {});
  event.waitUntil(Promise.all([notification, badge]));
});

self.addEventListener("notificationclick", (event) => {
  event.notification.close();
  const threadId = event.notification.data?.threadId;
  event.waitUntil(
    self.clients.matchAll({ type: "window", includeUncontrolled: true }).then((clients) => {
      const target = clients.find((client) => "focus" in client && new URL(client.url).pathname === "/");
      if (target) {
        if (threadId) target.postMessage({ type: "openThread", threadId });
        return target.focus();
      }
      const url = threadId ? `/?thread=${encodeURIComponent(threadId)}` : "/";
      return self.clients.openWindow?.(url);
    }),
  );
});
