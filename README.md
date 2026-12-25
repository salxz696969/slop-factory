<p align="center"><img src="./assets/prod/logo.svg" width="96" height="96" alt="Slop Factory logo" /></p>

<h1 align="center">Slop Factory</h1>

<p align="center">Forked from <a href="https://github.com/pingdotgg/t3code">T3 Code</a> by T3 Tools, Inc.</p>

A personal control panel for coding agents such as Claude Code and Codex. Agents run on your own computer, and you drive them from the desktop, a browser or a phone.

> **Unofficial.** I forked this from the T3 Code source code for my own use. It is not affiliated with, endorsed by or maintained by T3 Tools, Inc. For the official app, go to [pingdotgg/t3code](https://github.com/pingdotgg/t3code).

## Run it

You need the Node version named in `package.json` and pnpm.

```sh
pnpm install
pnpm run dev
```

Open the pairing URL that the dev runner prints. The plain address does not sign in a new browser. Development data is kept in `~/.t3/dev`, away from an installed copy of T3 Code.

## The Rust app

`slop-factory.exe` on the [Releases page](https://github.com/salxz696969/slop-factory/releases) is a rewrite in Rust: one Windows program with its own window and server, without Node or a web page. Its code is in [rust-ui](./rust-ui/README.md) and [rust](./rust/README.md).

## What differs from the original

- The name, logo and icons, in the app and its translations.
- The original project's websites (`apps/marketing` and `apps/docs`) are removed.
- The app no longer asks for a GitHub star.
- Issue triage points to this repository.

The app's other features are unchanged. A few T3 names remain on purpose: T3 Connect and T3 Chat are real services, the phone app in the stores is still called T3 Code, and internal names such as `@t3tools/*`, `T3CODE_*` and `~/.t3` are kept so that the phone app and updates from the original keep working.

## License

The source code is under the [MIT License](./LICENSE), copyright T3 Tools Inc. The original project's names and logos are not covered by it. See [TRADEMARK.md](./TRADEMARK.md).
