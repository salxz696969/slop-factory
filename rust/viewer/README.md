# The page for files

The window shows code in Monaco, and files that it cannot draw itself (videos, 3D models, documents, tables, archives
and more), in a small page of its own. `rust/src/viewer_page.rs` serves it, `rust-ui/src/files_page.rs` puts it into
the window and talks with it.

- `source/page.ts` takes what the window says and shows a file. `source/kinds/` has a reader for each kind.
- `source/editor.ts` is the editor.
- `built/` is what the server has in it. After a change in `source/`, run `npm install && npm run build` here, and
  commit both.
- `built/LICENSES.txt` has the licenses of the libraries.
