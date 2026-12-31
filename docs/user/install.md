# Install and update

All files are on the [Releases page](https://github.com/salxz696969/slop-factory/releases).

The app has no paid certificate from Apple or Microsoft, so your system asks once whether you trust it.

## Mac

macOS 12 or later, with Apple silicon or Intel.

1. Download `slop-factory-mac.zip`, open it, and move **Slop Factory** to Applications.
2. Open it. macOS refuses the first time.
3. Go to **System Settings → Privacy & Security**, and choose **Open Anyway**.

## Windows

Windows 10 or 11.

1. Download `slop-factory-setup.exe` and open it.
2. If Windows warns you, choose **More info**, then **Run anyway**.
3. Choose **Install**. The app is then in the Start menu.

`slop-factory.exe` is the same app without installing: it runs from where it is.

## Linux

A computer with an x86_64 processor, and Ubuntu 22.04 or something as new.

```sh
tar -xzf slop-factory-linux-x86_64.tar.gz
./slop-factory/slop-factory-setup
```

The app is then among your programs, and `slop-factory` starts it from a terminal. `slop-factory-setup --quiet` asks nothing.

On Linux there is no browser inside the app and no voice typing.

## Updates

The app looks for new versions by itself, and a button appears when there is one. It waits until your agents are done, unless
you choose to update at once. Work that was cut off goes on in the new version.

An app that you built yourself has no update button.

## Remove it

- **Mac**: move it to the Trash.
- **Windows**: **Settings → Apps → Slop Factory → Uninstall**.
- **Linux**: `slop-factory uninstall`.

Your chats stay. They are in the folder `.slop-factory-rust-full` in your home folder; delete it too if you want nothing left.
