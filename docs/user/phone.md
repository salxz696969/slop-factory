# Use it from a phone

Your phone can show your chats, answer agents and start new ones. The agents still run on your computer, so it has to stay on, with
Slop Factory open.

## Connect an iPhone

Both need [Tailscale](https://tailscale.com), a free private network between your own devices.

1. Install Tailscale on the computer and the iPhone, and sign in to the same account on both.
2. On the computer run `tailscale serve --bg --https=8443 http://127.0.0.1:14073`
3. Open **Settings → Devices → Connect iPhone** and scan the code with the camera. It is valid for five minutes.
4. In Safari choose **Share → Add to Home Screen**.

Open it from the Home Screen and allow alerts, and it tells you when an agent is done or needs you. The bell beside a project in
**Projects** mutes that one.

## Who is connected

**Authorized clients** in **Settings → Devices** lists every device. **Revoke** shuts one out. **Create pairing link** makes a link for
another one, and you choose what it may do. Give it only to people you trust: with all permissions it can do everything on your computer
that you can do.
