<p align="center"><img src="./assets/prod/logo.svg" width="96" height="96" alt="Slop Factory logo" /></p>

<h1 align="center">Slop Factory</h1>

<p align="center">Forked from <a href="https://github.com/pingdotgg/t3code">T3 Code</a> by T3 Tools, Inc.</p>

A personal control panel for coding agents such as Claude Code and Codex. Agents run on your own computer, and you drive them from one app for Mac, Windows and Linux, written in Rust.

> **Unofficial.** I forked this from the T3 Code source code for my own use. It is not affiliated with, endorsed by or maintained by T3 Tools, Inc. For the official app, go to [pingdotgg/t3code](https://github.com/pingdotgg/t3code).

## The Rust app

Get it from the [Releases page](https://github.com/salxz696969/slop-factory/releases):

| System                              | File                                |
| ----------------------------------- | ----------------------------------- |
| Mac, Apple silicon or Intel         | `slop-factory-mac.zip`              |
| Windows 10 or 11                    | `slop-factory-setup.exe`            |
| Linux, x86_64, Ubuntu 22.04 or later | `slop-factory-linux-x86_64.tar.gz` |

The app is not signed by Apple or Microsoft, so the system asks the first time: [how to install it](./docs/user/install.md). The
[help](./docs/user/README.md) says what it can do. Its code is in [rust-ui](./rust-ui/README.md) and [rust](./rust/README.md).

### Use it from an iPhone

The desktop server also serves a phone web app with the four thread groups, project switching, AI account limits and btw chat. You can start a thread, follow replies live and answer an agent's questions or approvals.

1. Connect the laptop and iPhone to the same Tailscale network.
2. On the laptop, run `tailscale serve --bg --https=8443 http://127.0.0.1:14073`. If Slop Factory was started with `--port`, use that port as the target.
3. In Slop Factory on the laptop, open **Settings → Devices → Connect iPhone**. Scan the QR code with the iPhone camera within five minutes.
4. In Safari, use **Share → Add to Home Screen** for quick access.

Keep the laptop awake with Slop Factory running for the phone to connect. Pairing can be revoked under **Authorized clients** on the laptop.

## What differs from the original

- The name, logo and icons, in the app and its translations.
- The original web app, server, desktop app, phone apps and websites are removed. The Rust app replaces them.
- The app no longer asks for a GitHub star.
- Issue triage points to this repository.

A few T3 names remain on purpose: T3 Connect and T3 Chat are real services, the phone app in the stores is still called T3 Code, and internal names such as `T3CODE_*` and `~/.t3` are kept.

## License

The source code is under the [MIT License](./LICENSE), copyright T3 Tools Inc. The original project's names and logos are not covered by it. See [TRADEMARK.md](./TRADEMARK.md).
