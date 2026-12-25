# Colors of links: report

- Tests: the code compiled at once. 373 tests pass, none fails, 1 was marked to be left out before. Format is clean; clippy has no warning on Linux and none for the Windows program.
- Not from this change (those files are the same on `main`): clippy with `--all-targets` for Windows does not compile (11 errors), because the tests use stand-in pages that exist only on Linux.
- Repaired: the card at a picture had the color of a file or web page; now it is pink. Links on the blue of your own messages were hard to read (3.1 to 1), so they are lighter there, at least 4.5 to 1.
- Repaired: signs stood about 1 pixel too high and were small in headings; a sign could stay alone at the end of a line before Chinese or Japanese words; table columns forgot the room of the sign.
- Pictures: looked at in 1440x900, 640x480 and at 150 percent, also in a side chat and in a message. Signs are sharp and on the line, and the colors are easy to tell apart. In a very narrow side chat (about 200 pixels) words in a table are still split, because there is no room.
- An ordinary link to a picture file, such as `[plan](plan.png)`, is amber like a file. Only a picture written as one (`![plan](plan.png)`) is pink.
- The Windows program starts in Wine with its server, takes typing and shows the links in a message.
- Not tested: a real Windows, ClearType on a real screen, real agents, and clicks on links by hand (their code is unchanged and its tests pass).
- Program: commit `7bd2cbd6eb3f5f9e2247f559c56a74027a568053`, SHA-256 `71b242e94909351b94d53f3168bb1eb76e4c88be51e4da8424d1c842cf87be3f`.
