//! Pictures of what the window draws, made on the processor, to look at a change in the cloud where no graphics card
//! is: `SHOTS=/some/folder cargo test shots -- --ignored`. Not part of the program.

use eframe::egui::{
    self, ColorImage, Context, ImageData, RawInput, Rect, TextureId, Ui, Vec2, epaint::Primitive, pos2,
};
use std::collections::HashMap;

/// The textures that the window has asked for, kept from picture to picture.
#[derive(Default)]
pub struct Camera {
    textures: HashMap<TextureId, ColorImage>,
    time: f64,
    /// Input that goes with the next picture only, such as the mouse.
    pub events: Vec<egui::Event>,
}

impl Camera {
    /// Draws `frames` pictures 50 ms apart, so that motion settles, and returns the last one, `scale` pixels a point.
    pub fn take(
        &mut self,
        ctx: &Context,
        size: Vec2,
        scale: f32,
        frames: usize,
        mut draw: impl FnMut(&mut Ui),
    ) -> image::RgbaImage {
        ctx.set_pixels_per_point(scale);
        let mut last = None;
        for _ in 0..frames.max(1) {
            self.time += 0.05;
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
                time: Some(self.time),
                predicted_dt: 0.05,
                focused: true,
                events: std::mem::take(&mut self.events),
                ..RawInput::default()
            };
            let mut output = ctx.run_ui(input, |ui| draw(ui));
            for (id, deltas) in &output.textures_delta.set {
                for delta in deltas {
                    let ImageData::Color(image) = &delta.image;
                    match delta.pos {
                        None => {
                            self.textures.insert(*id, (**image).clone());
                        }
                        Some([x, y]) => {
                            if let Some(whole) = self.textures.get_mut(id) {
                                for row in 0..image.height() {
                                    for col in 0..image.width() {
                                        whole[(x + col, y + row)] = image[(col, row)];
                                    }
                                }
                            }
                        }
                    }
                }
            }
            output.textures_delta.clear();
            last = Some(output.shapes);
        }
        let meshes = ctx.tessellate(last.unwrap_or_default(), scale);
        let (wide, high) = ((size.x * scale) as u32, (size.y * scale) as u32);
        let mut picture = vec![[0.0f32; 3]; (wide * high) as usize];
        for clipped in meshes {
            let Primitive::Mesh(mesh) = clipped.primitive else { continue };
            let clip = clipped.clip_rect;
            let texture = self.textures.get(&mesh.texture_id);
            for corners in mesh.indices.as_chunks::<3>().0 {
                let [a, b, c] = [0, 1, 2].map(|it| mesh.vertices[corners[it] as usize]);
                let point = |at: egui::Pos2| pos2(at.x * scale, at.y * scale);
                let (pa, pb, pc) = (point(a.pos), point(b.pos), point(c.pos));
                let area = (pb.x - pa.x) * (pc.y - pa.y) - (pc.x - pa.x) * (pb.y - pa.y);
                if area.abs() < 1e-6 {
                    continue;
                }
                let left = pa.x.min(pb.x).min(pc.x).max(clip.left() * scale).max(0.0).floor() as i32;
                let right = pa.x.max(pb.x).max(pc.x).min(clip.right() * scale).min(wide as f32).ceil() as i32;
                let top = pa.y.min(pb.y).min(pc.y).max(clip.top() * scale).max(0.0).floor() as i32;
                let bottom = pa.y.max(pb.y).max(pc.y).min(clip.bottom() * scale).min(high as f32).ceil() as i32;
                for y in top..bottom {
                    for x in left..right {
                        let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                        let wa = ((pb.x - px) * (pc.y - py) - (pc.x - px) * (pb.y - py)) / area;
                        let wb = ((pc.x - px) * (pa.y - py) - (pa.x - px) * (pc.y - py)) / area;
                        let wc = 1.0 - wa - wb;
                        if wa < -1e-4 || wb < -1e-4 || wc < -1e-4 {
                            continue;
                        }
                        let mix = |f: &dyn Fn(egui::epaint::Vertex) -> f32| wa * f(a) + wb * f(b) + wc * f(c);
                        let color: [f32; 4] =
                            [0, 1, 2, 3].map(|ch| mix(&|v: egui::epaint::Vertex| f32::from(v.color[ch]) / 255.0));
                        let mut cover = [color[3]; 3];
                        let mut paint = [color[0], color[1], color[2]];
                        if let Some(texture) = texture {
                            let u = mix(&|v: egui::epaint::Vertex| v.uv.x) * texture.width() as f32;
                            let v = mix(&|v: egui::epaint::Vertex| v.uv.y) * texture.height() as f32;
                            let at = ((u as usize).min(texture.width() - 1), (v as usize).min(texture.height() - 1));
                            let texel = texture[at].to_array().map(|it| f32::from(it) / 255.0);
                            if texel[3] == 0.0 && texel[0] + texel[1] + texel[2] > 0.0 {
                                // ClearType: a cover for each channel.
                                for ch in 0..3 {
                                    cover[ch] = texel[ch] * color[3];
                                    paint[ch] = color[ch] / color[3].max(1e-4) * cover[ch];
                                }
                            } else {
                                cover = [texel[3] * color[3]; 3];
                                paint = [0, 1, 2].map(|ch| texel[ch] * color[ch]);
                            }
                        }
                        let pixel = &mut picture[(y as u32 * wide + x as u32) as usize];
                        for ch in 0..3 {
                            pixel[ch] = paint[ch] + pixel[ch] * (1.0 - cover[ch]);
                        }
                    }
                }
            }
        }
        image::RgbaImage::from_fn(wide, high, |x, y| {
            let [r, g, b] = picture[(y * wide + x) as usize].map(|it| (it.clamp(0.0, 1.0) * 255.0).round() as u8);
            image::Rgba([r, g, b, 255])
        })
    }
}

/// Where pictures go, or nothing when nobody asked for them.
pub fn folder() -> Option<std::path::PathBuf> {
    std::env::var_os("SHOTS").map(std::path::PathBuf::from)
}

/// Saves a picture under `name` in the folder that `SHOTS` names.
pub fn save(picture: &image::RgbaImage, name: &str) {
    if let Some(folder) = folder() {
        std::fs::create_dir_all(&folder).unwrap();
        picture.save(folder.join(format!("{name}.png"))).unwrap();
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::app::fake;
    use crate::pages::Sheet;
    use crate::viewers::View;

    /// What each page and view shows before the server has answered: `SHOTS=folder cargo test waiting_shots -- --ignored`.
    #[test]
    #[ignore = "makes pictures to look at"]
    fn waiting_shots() {
        let mut camera = Camera::default();
        let take = |camera: &mut Camera, app: &mut crate::app::App, name: &str| {
            let ctx = app.ctx.clone();
            let picture = camera.take(&ctx, Vec2::new(1400.0, 900.0), 1.0, 12, |ui| app.window(ui));
            save(&picture, &format!("waiting-{name}"));
        };
        for (sheet, name) in [
            (Sheet::Usage, "usage"),
            (Sheet::Activity, "activity"),
            (Sheet::Upstream, "upstream"),
            (Sheet::Settings, "settings"),
        ] {
            let (mut app, _wire) = fake::window();
            crate::theme::install(&app.ctx);
            app.open_sheet(sheet);
            take(&mut camera, &mut app, name);
        }
        for (view, name) in [(View::Files, "files"), (View::Changes, "changes"), (View::Repo, "repo")] {
            let (mut app, _wire) = fake::window();
            crate::theme::install(&app.ctx);
            app.open_view(view);
            take(&mut camera, &mut app, name);
        }
        let (mut app, _wire) = fake::window();
        crate::theme::install(&app.ctx);
        take(&mut camera, &mut app, "thread");
    }

    /// The window as it is, and while Ctrl alone is held: `SHOTS=folder cargo test ctrl_shots -- --ignored`.
    #[test]
    #[ignore = "makes pictures to look at"]
    fn ctrl_shots() {
        let size = Vec2::new(1400.0, 900.0);
        for (view, name) in [(None, "thread"), (Some(View::Files), "files"), (Some(View::Changes), "changes")] {
            let (mut app, _wire) = fake::window();
            crate::theme::install(&app.ctx);
            if let Some(view) = view {
                app.open_view(view);
            }
            let ctx = app.ctx.clone();
            let mut camera = Camera::default();
            save(&camera.take(&ctx, size, 1.0, 12, |ui| app.window(ui)), &format!("keys-{name}"));
            camera.events.push(egui::Event::ModifiersChanged(egui::Modifiers::CTRL));
            save(&camera.take(&ctx, size, 1.0, 12, |ui| app.window(ui)), &format!("keys-{name}-ctrl"));
        }
    }

    /// Accounts of three agents with limits, for pictures of the list of models.
    /// The open thread has so much running in the background, and a context that is partly used.
    fn work_runs(app: &mut crate::app::App, count: usize) {
        with_accounts(app);
        app.conversation.usage = Some((48_000, 200_000));
        let since = |minutes: i64| (chrono::Utc::now() - chrono::Duration::minutes(minutes)).to_rfc3339();
        let tasks = [
            serde_json::json!({ "taskId": "a", "kind": "monitor", "description": "Watch the test run",
                "command": "tail -f target/tests.log | grep --line-buffered FAILED", "startedAt": since(4) }),
            serde_json::json!({ "taskId": "b", "kind": "command", "command": "npm run dev", "startedAt": since(83) }),
            serde_json::json!({ "taskId": "c", "kind": "subagent", "description": "Look for unused styles",
                "startedAt": since(1) }),
        ];
        if let Some(thread) = app.open.as_ref().and_then(|open| app.shell.threads.get_mut(open)) {
            thread.pending_background_tasks = tasks.into_iter().take(count).collect();
        }
    }

    pub fn with_accounts(app: &mut crate::app::App) {
        use serde_json::json;
        let effort = json!({ "optionDescriptors": [{ "id": "effort", "type": "select", "label": "Effort", "options": [
            { "id": "low", "label": "Low" }, { "id": "medium", "label": "Medium" },
            { "id": "high", "label": "High", "isDefault": true }, { "id": "max", "label": "Max" } ] }] });
        let now = chrono::Utc::now();
        let at = |hours: i64| (now + chrono::Duration::hours(hours)).to_rfc3339();
        let limits = |five: f64, week: f64| {
            json!({ "windows": [
            { "id": "five_hour", "kind": "session", "label": "Session", "usedPercent": five, "resetsAt": at(3) },
            { "id": "seven_day", "kind": "weekly", "label": "Weekly", "usedPercent": week, "resetsAt": at(70) } ] })
        };
        let claude = json!([
            { "slug": "claude-opus-4-5", "name": "Claude Opus 4.5", "isDefault": true, "capabilities": effort },
            { "slug": "claude-sonnet-4-5", "name": "Claude Sonnet 4.5", "capabilities": effort },
            { "slug": "claude-haiku-4-5", "name": "Claude Haiku 4.5" } ]);
        let codex = json!([
            { "slug": "gpt-5.2-codex", "name": "GPT-5.2-Codex", "isDefault": true, "capabilities": effort },
            { "slug": "gpt-5.2", "name": "GPT-5.2", "capabilities": effort } ]);
        let google = json!([{ "slug": "gemini-3-pro", "name": "Gemini 3 Pro", "isDefault": true },
            { "slug": "gemini-3-flash", "name": "Gemini 3 Flash" } ]);
        let account = |id: &str, driver: &str, email: &str, plan: &str, models: &serde_json::Value, five, week| {
            json!({
            "instanceId": id, "driver": driver, "enabled": true, "installed": true, "models": models,
            "displayName": id, "status": "ready", "auth": { "email": email, "label": plan, "status": "authenticated" },
            "usageLimits": limits(five, week) })
        };
        app.config.providers = vec![
            account("claude-work", "claudeAgent", "work@example.com", "Claude Max Subscription", &claude, 34.0, 61.0),
            account("claude-home", "claudeAgent", "home@example.com", "Claude Pro Subscription", &claude, 92.0, 40.0),
            account("codex", "codex", "me@example.com", "ChatGPT Plus Subscription", &codex, 12.0, 88.0),
            account("google", "antigravity", "me@gmail.com", "", &google, 5.0, 20.0),
        ];
        app.config.settings["favorites"] = json!([
            { "provider": "claude-work", "model": "claude-opus-4-5" },
            { "provider": "claude-home", "model": "claude-sonnet-4-5" },
            { "provider": "codex", "model": "gpt-5.2-codex" } ]);
        let model = json!({ "instanceId": "claude-work", "model": "claude-opus-4-5" });
        for thread in app.shell.threads.values_mut() {
            thread.model_selection = serde_json::from_value(model.clone()).unwrap();
        }
    }

    /// The list of models as it opens: `SHOTS=folder cargo test picker_shots -- --ignored`.
    #[test]
    #[ignore = "makes pictures to look at"]
    fn picker_shots() {
        let size = Vec2::new(1400.0, 900.0);
        for (tab, words) in [("favorites", ""), ("all", ""), ("search", "son"), ("empty", "")] {
            let (mut app, _wire) = fake::window();
            crate::theme::install(&app.ctx);
            with_accounts(&mut app);
            let ctx = app.ctx.clone();
            let mut camera = Camera::default();
            camera.take(&ctx, size, 1.0, 4, |ui| app.window(ui));
            app.composer.show_models = true;
            if tab == "empty" {
                app.config.settings["favorites"] = serde_json::json!([]);
            }
            camera.take(&ctx, size, 1.0, 2, |ui| app.window(ui));
            app.composer.picker.all = tab == "all";
            app.composer.search = words.to_owned();
            save(&camera.take(&ctx, size, 1.0, 12, |ui| app.window(ui)), &format!("picker-{tab}"));
        }
    }

    /// A window with projects and threads that look like those of a person.
    pub fn busy() -> (crate::app::App, fake::Wire) {
        use serde_json::json;
        let (mut app, wire) = fake::window();
        let now = chrono::Utc::now();
        let ago = |minutes: i64| (now - chrono::Duration::minutes(minutes)).to_rfc3339();
        let project = |id: &str, title: &str, icon: &str, color: &str| {
            json!({ "id": id, "title": title, "workspaceRoot": format!("/code/{id}"),
                "projectIcon": { "kind": "lucide", "name": icon, "color": color } })
        };
        let model = json!({ "instanceId": "claude-work", "model": "claude-opus-4-5" });
        let thread = |id: &str, project: &str, title: &str, minutes: i64, more: serde_json::Value| {
            let mut thread = json!({ "id": id, "projectId": project, "title": title, "modelSelection": model,
                "runtimeMode": "full-access", "lineage": {}, "createdAt": ago(minutes + 40), "updatedAt": ago(minutes),
                "latestUserMessageAt": ago(minutes), "latestRunRequestedAt": ago(minutes + 9), "latestRunId": format!("{id}-r"),
                "latestRunStartedAt": ago(minutes + 9), "latestRunCompletedAt": ago(minutes), "status": "completed",
                "lastVisitedAt": ago(minutes - 1), "branch": "main" });
            for (key, value) in more.as_object().into_iter().flatten() {
                thread[key] = value.clone();
            }
            thread
        };
        let runs = json!({ "status": "running", "activeRunId": "x", "activityRunStatus": "running",
            "activityRunStartedAt": ago(3), "latestRunCompletedAt": null });
        let asks = json!({ "status": "waiting", "pendingRuntimeRequest": { "id": "q", "kind": "user_input" } });
        let settled = json!({ "settledAt": ago(200) });
        app.shell.apply(json!({ "kind": "snapshot", "snapshot": {
            "projects": [project("bakery", "Moon Bakery", "rocket", "orange"), project("synth", "Tiny Synth", "music", "violet"),
                project("planes", "Paper Planes", "plane", "sky")],
            "threads": [
                thread("a", "bakery", "Add a cart that keeps its items", 4, json!({})),
                thread("b", "bakery", "Fix the oven timer on Safari", 1, runs),
                thread("d", "bakery", "Which payment service should we use?", 16, asks),
                thread("e", "bakery", "Write the opening page", 300, settled.clone()),
                thread("f", "bakery", "Move the menu to the new table", 900, settled),
                thread("c", "synth", "Knobs that turn with the wheel", 30, json!({})),
            ],
        } }));
        app.shell.loaded = true;
        with_accounts(&mut app);
        app.stored.tabs = ["bakery", "synth", "planes"].map(crate::stored::ProjectTab::of).into();
        app.stored.active = Some("bakery".into());
        app.go_to_thread("a");
        let items = [
            json!({ "type": "user_message", "text": "The cart forgets everything when I reload the page. Can you make it keep its items?" }),
            json!({ "type": "reasoning", "text": "The cart lives only in memory." }),
            json!({ "type": "command_execution", "input": "cd web && NODE_ENV=test npm test -- --grep \"cart $NAME\" src/cart.ts 2>&1 | tail -5  # only the cart", "output": "12 passed" }),
            json!({ "type": "assistant_message", "text": "The cart now **keeps its items** after a reload.\n\n### What changed\n\n- `cart.ts` saves each change to the storage of the browser\n- old carts are thrown away after 30 days\n- the badge counts pieces, not lines\n\n```ts\n// Keep the cart for a month.\nexport function save(cart: Cart) {\n  const until = Date.now() + 30 * DAY;\n  localStorage.setItem(\"cart\", JSON.stringify({ cart, until }));\n}\n```\n\nAll 12 tests pass. See [cart.ts](/code/bakery/src/cart.ts) for the details." }),
            json!({ "type": "user_message", "text": "Great. Now show a small message when something is added." }),
            json!({ "type": "assistant_message", "text": "Done. A message slides in at the lower edge and goes away after three seconds.\n\n| Where | What |\n| --- | --- |\n| Desktop | lower right |\n| Phone | above the tab bar |" }),
        ];
        let items: Vec<_> = items
            .into_iter()
            .enumerate()
            .map(|(place, mut item)| {
                item["id"] = format!("i{place}").into();
                item["runId"] = (if place < 4 { "r0" } else { "r1" }).into();
                item["ordinal"] = place.into();
                item["status"] = "completed".into();
                item
            })
            .collect();
        let runs: Vec<_> = (0..2)
            .map(|place| {
                json!({ "id": format!("r{place}"), "ordinal": place + 1, "status": "completed",
            "startedAt": ago(20 - place * 8), "completedAt": ago(18 - place * 8) })
            })
            .collect();
        let projection =
            json!({ "thread": { "id": "a", "projectId": "bakery", "lineage": {} }, "runs": runs, "turnItems": items });
        let _ = app.conversation.apply(json!({ "kind": "snapshot", "snapshotSequence": 1, "projection": projection }));
        app.conversation.loaded = true;
        (app, wire)
    }

    /// The looks as the phone page gets them, for pictures of it.
    #[test]
    #[ignore = "writes files"]
    fn phone_looks() {
        let folder = std::path::PathBuf::from(std::env::var("SHOTS").unwrap());
        for theme in crate::look::THEMES {
            for mode in [crate::look::Mode::Dark, crate::look::Mode::Light] {
                let choice = crate::look::Choice { theme: theme.id.into(), mode, ..Default::default() };
                let name = format!("{}-{mode:?}.json", theme.id).to_lowercase();
                std::fs::write(folder.join(name), crate::look::for_phone(&choice).to_string()).unwrap();
            }
        }
    }

    /// Each place of the window in one look: `SHOTS=folder THEME=dawn MODE=light cargo test tour_shots -- --ignored`.
    /// `ONLY=thread,settings` makes a few of them, `LAYOUT=studio` shows the other layout.
    #[test]
    #[ignore = "makes pictures to look at"]
    fn tour_shots() {
        use crate::look::{Choice, Mode};
        let var = |name: &str| std::env::var(name).ok();
        let mode = if var("MODE").as_deref() == Some("light") { Mode::Light } else { Mode::Dark };
        let theme = var("THEME").unwrap_or_else(|| "frosted".into());
        let only = var("ONLY");
        let size = if var("TALL").is_some() {
            Vec2::new(1000.0, 1500.0)
        } else if var("SMALL").is_some() {
            Vec2::new(860.0, 620.0)
        } else {
            Vec2::new(1400.0, 900.0)
        };
        let small = if var("SMALL").is_some() { "-small" } else { "" };
        let scale = if var("SHARP").is_some() { 2.0 } else { 1.0 };
        type Stop = (&'static str, fn(&mut crate::app::App));
        fn welcome(app: &mut crate::app::App, step: usize) {
            let known = |one: &slop_factory_server::agents::Agent| {
                let here = ["claudeAgent", "codex", "copilot", "cursor"].contains(&one.driver);
                serde_json::json!({ "driver": one.driver, "installed": here })
            };
            app.hear_agents(Ok(slop_factory_server::agents::ALL.iter().map(known).collect()));
            app.open_welcome();
            app.welcome_step(step);
        }
        let stops: &[Stop] = &[
            ("welcome", |app| welcome(app, 0)),
            ("welcome-light", |app| welcome(app, 1)),
            ("welcome-agents", |app| welcome(app, 2)),
            ("welcome-folder", |app| welcome(app, 3)),
            ("add", |app| {
                welcome(app, 0);
                app.welcome = None;
                app.open_sheet(Sheet::Settings);
                app.open_new_account();
            }),
            ("tools", |app| {
                app.new_account = None;
                app.show_tool_servers(false);
                app.show_claude_tools();
            }),
            ("tools-add", |app| app.show_tool_servers(true)),
            ("advanced", |app| {
                app.show_tool_servers(false);
                app.address = "http://127.0.0.1:1".into();
                app.open_part(crate::pages::Part::Advanced);
            }),
            ("thread", |app| {
                app.show_tool_servers(false);
                app.sheet = None;
            }),
            // Work with pictures that the agent looked at, and two messages that wait.
            ("looked", |app| {
                let mut sequence = 1;
                let mut read = |event: serde_json::Value| {
                    sequence += 1;
                    let change = serde_json::json!({ "kind": "event", "sequence": sequence, "event": event });
                    let _ = app.conversation.apply(change);
                };
                let run = |id: &str, ordinal: u8, status: &str| {
                    serde_json::json!({ "type": "run.updated", "payload": {
                    "id": id, "ordinal": ordinal, "status": status, "userMessageId": format!("m-{id}"),
                    "startedAt": chrono::Utc::now().to_rfc3339() } })
                };
                read(run("live", 7, "running"));
                for (place, name) in ["home.png", "cart.png", "phone.jpg"].into_iter().enumerate() {
                    read(serde_json::json!({ "type": "turn-item.updated", "payload": {
                        "id": format!("look{place}"), "runId": "live", "ordinal": 50 + place, "type": "dynamic_tool",
                        "status": "completed", "toolName": "Read", "title": format!("Read {name}"), "outputPictures": 1,
                        "input": { "file_path": format!("/code/bakery/{name}") } } }));
                }
                for (ordinal, text) in [(8, "Also make the button larger"), (9, "And then run the tests again")] {
                    let id = format!("wait{ordinal}");
                    read(run(&id, ordinal, "queued"));
                    read(serde_json::json!({ "type": "message.updated", "payload": {
                        "id": format!("m-{id}"), "role": "user", "text": text } }));
                }
                let colors = [(70, 110, 200), (200, 130, 70), (80, 160, 120)];
                for ((place, name), (r, g, b)) in ["home.png", "cart.png", "phone.jpg"].iter().enumerate().zip(colors) {
                    let picture = egui::ColorImage::filled([480, 300], egui::Color32::from_rgb(r, g, b));
                    let key = format!("{}look{place}/0/{name}", crate::pictures::SMALL);
                    app.pictures.replace(&app.ctx.clone(), &key, picture);
                }
            }),
            // A folder of projects without a repository of its own, and its list.
            ("repos", |app| {
                app.open_view(View::Changes);
                crate::repos::tests::fill(app);
            }),
            ("dictating", |app| app.show_dictation(true)),
            ("shell", |app| {
                app.show_dictation(false);
                for key in ["group:i1", "i2", "r0"] {
                    app.timeline.opened.insert(key.into());
                }
                app.timeline.outputs.insert("i2".into(), Some(serde_json::json!({ "output": "12 passed" })));
                let reply = app.conversation.items.iter_mut().rfind(|item| item.kind == "assistant_message");
                if let Some(reply) = reply {
                    reply.text = "```bash\n# Put it on the server\nfor host in one two; do\n  VERSION=1.2 ssh -p 22 \"$host\" \"cd /srv && git pull --ff-only\" > out.log || exit 1\ndone\ngit commit -am 'Fix the cart' && docker compose up -d --scale web=3\npython3 - <<'EOF'\nimport os\nprint(os.environ[\"HOME\"])  # where\nEOF\n```".into();
                    reply.version += 1;
                }
            }),
            ("new", |app| app.show_draft()),
            ("choose", |app| app.new_tab()),
            ("projects", |app| {
                app.add_project_beside("synth", None, crate::split::Side::Right);
                app.focus_project("bakery");
            }),
            ("grouped", |app| app.show_all_projects(true)),
            ("picture", |app| {
                let picture = egui::ColorImage::filled([844, 1300], egui::Color32::from_rgb(60, 90, 150));
                app.pictures.replace(&app.ctx.clone(), "x", picture);
                app.enlarged = Some(("x".into(), false));
            }),
            ("files", |app| app.open_view(View::Files)),
            ("changes", |app| app.open_view(View::Changes)),
            ("repo", |app| app.open_view(View::Repo)),
            ("settings", |app| app.open_sheet(Sheet::Settings)),
            ("look", |app| app.open_look_page()),
            ("pet", |app| app.open_look_page()),
            ("usage", |app| app.open_sheet(Sheet::Usage)),
            ("activity", |app| app.open_sheet(Sheet::Activity)),
            ("upstream", |app| app.open_sheet(Sheet::Upstream)),
            ("palette", |app| app.open_palette()),
            ("models", |app| app.composer.show_models = true),
            ("effort", |app| app.composer.opens = Some("effort")),
            ("terminal", |app| app.toggle_terminals()),
            ("gone", |app| {
                app.open_page_tab("https://example.com/", crate::browser::DEFAULT);
                for tab in app.browser.tabs.values_mut() {
                    tab.gone = Some("The program behind it ended.".into());
                }
            }),
            ("failed", |app| {
                app.open_page_tab("http://localhost:3000/", crate::browser::DEFAULT);
                for tab in app.browser.tabs.values_mut() {
                    (tab.failed, tab.details) = (Some("ERR_CONNECTION_REFUSED".into()), true);
                }
            }),
            ("foot", |app| {
                let stats: Vec<_> = crate::meters::STATS.map(|(id, _)| id.to_owned()).into();
                if std::env::var("STATS").is_err() {
                    app.wear(Choice { stats, ..app.stored.look.clone() });
                }
                let host = serde_json::json!({ "availableMemoryBytes": 7_u64 << 30, "totalMemoryBytes": 24_u64 << 30,
                    "cpuUtilization": 0.42, "gpuUtilization": 0.17,
                    "network": { "kind": "wifi", "receivedBytesPerSecond": 340_000, "sentBytesPerSecond": 4_000 },
                    "systemDisk": { "drive": null, "utilization": 0.05 } });
                app.host = crate::meters::Host::after(&app.host, &host);
                with_accounts(app);
                app.conversation.usage = Some((48_000, 200_000));
                let day = serde_json::json!({ "costUsd": 12.4, "totals": { "outputTokens": 3_400_000 } });
                app.today.hear(&serde_json::json!({ "buckets": [day] }));
            }),
            ("context", |app| {
                app.conversation.usage = Some((48_000, 200_000));
                for provider in &mut app.config.providers {
                    provider["slashCommands"] = serde_json::json!([{ "name": "compact" }]);
                    for model in provider["models"].as_array_mut().into_iter().flatten() {
                        model["contextSizes"] = serde_json::json!({ "recommended": 200_000, "offered": [1_000_000],
                            "least": 100_000, "most": 1_000_000 });
                    }
                }
                app.composer.opens = Some("context");
            }),
            ("work", |app| {
                work_runs(app, std::env::var("TASKS").map_or(3, |count| count.parse().unwrap()));
                app.composer.lists_work = app.open.clone().filter(|_| std::env::var("CLOSED").is_err());
            }),
            ("screen", |app| {
                let thread = app.open.clone();
                app.hear_page_question(
                    &serde_json::json!({ "id": 1, "do": "screen-ask", "threadId": thread, "account": "Claude" }),
                );
            }),
            ("screen-settings", |app| {
                app.hear_page_question(
                    &serde_json::json!({ "id": 1, "do": "screen-ask", "threadId": "x", "account": "Claude" }),
                );
                app.open_sheet(Sheet::Settings);
            }),
            // With the files that `FILES` names, one after the other with a comma between.
            ("cards", |app| {
                let files = std::env::var("FILES").unwrap_or_default();
                let named: Vec<String> = files.split(',').map(|file| format!("`{file}`")).collect();
                let reply = app.conversation.items.iter_mut().rfind(|item| item.kind == "assistant_message");
                if let Some(reply) = reply {
                    reply.text = format!("All of it is ready: {}.", named.join(", "));
                    reply.version += 1;
                }
            }),
            ("nothing", |app| {
                app.shell.threads.clear();
                app.show_draft();
            }),
            ("starting", |app| app.page = crate::app::Page::Starting(None)),
            ("problem", |app| {
                app.page = crate::app::Page::Starting(Some("The port is taken by another program.".into()))
            }),
            ("signin", |app| app.page = crate::app::Page::SignIn { link: String::new(), problem: None, answer: None }),
        ];
        for (name, go) in stops.iter().copied() {
            if only.as_ref().is_some_and(|only| !only.split(',').any(|it| it == name)) {
                continue;
            }
            let (mut app, _wire) = busy();
            app.stored.look = Choice { theme: theme.clone(), mode, ..Choice::default() };
            if let Some(scene) = var("SCENE") {
                app.stored.look.scene = Some(scene).filter(|it| it != "none");
            }
            if var("PET").as_deref() == Some("sidebar") {
                app.stored.look.pet_place = crate::look::PetPlace::Sidebar;
            }
            if var("LAYOUT").as_deref() == Some("studio") {
                app.stored.look.layout = crate::look::Layout::Studio;
            }
            crate::look::choose(app.stored.look.clone());
            crate::theme::install(&app.ctx);
            let ctx = app.ctx.clone();
            let mut camera = Camera::default();
            camera.take(&ctx, size, scale, 3, |ui| app.window(ui));
            go(&mut app);
            // `CLICK=x,y` shows what opens there.
            if let Some((x, y)) = var("CLICK").as_deref().and_then(|at| at.split_once(',')) {
                camera.take(&ctx, size, scale, 3, |ui| app.window(ui));
                let pos = egui::pos2(x.parse().unwrap_or(0.0), y.parse().unwrap_or(0.0));
                camera.events.push(egui::Event::PointerMoved(pos));
                camera.take(&ctx, size, scale, 1, |ui| app.window(ui));
                for pressed in [true, false] {
                    let (button, modifiers) = (egui::PointerButton::Primary, egui::Modifiers::NONE);
                    camera.events.push(egui::Event::PointerButton { pos, button, pressed, modifiers });
                }
            }
            if name == "pet" {
                // Far down on the page of the look, by `DOWN` points.
                let down = var("DOWN").and_then(|it| it.parse().ok()).unwrap_or(2300.0);
                camera.take(&ctx, size, scale, 8, |ui| app.window(ui));
                camera.events.push(egui::Event::PointerMoved((size / 2.0 + Vec2::new(120.0, 0.0)).to_pos2()));
                camera.take(&ctx, size, scale, 2, |ui| app.window(ui));
                camera.events.push(egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: Vec2::new(0.0, -down),
                    phase: egui::TouchPhase::Move,
                    modifiers: egui::Modifiers::NONE,
                    source: egui::MouseWheelSource::Unknown,
                });
            }
            if name == "cards" {
                // The reply is written out first.
                camera.take(&ctx, size, scale, 90, |ui| app.window(ui));
                std::thread::sleep(std::time::Duration::from_secs(3));
            }
            let picture = camera.take(&ctx, size, scale, 14, |ui| app.window(ui));
            save(&picture, &format!("{theme}-{}-{name}{small}", if mode == Mode::Light { "light" } else { "dark" }));
        }
    }

    /// The real window for each appearance pair: `SHOTS=folder cargo test menu_shots -- --ignored --exact`.
    #[test]
    #[ignore = "makes pictures to look at"]
    fn menu_shots() {
        use crate::look::{Choice, Layout, Mode};
        let size = Vec2::new(1000.0, 620.0);
        let base = Choice {
            theme: "frosted".into(),
            mode: Mode::Light,
            scene: None,
            mascot: false,
            pets: false,
            ..Choice::default()
        };
        let shots = [
            ("bars-classic", Choice { old_chrome: true, ..base.clone() }),
            ("bars-standard", Choice { old_chrome: false, ..base.clone() }),
            ("layout-messages", Choice { layout: Layout::Messages, ..base.clone() }),
            ("layout-studio", Choice { layout: Layout::Studio, ..base.clone() }),
            ("glass-on", Choice { glass: true, scene: Some("koi".into()), ..base.clone() }),
            ("glass-off", Choice { glass: false, scene: Some("koi".into()), ..base.clone() }),
            ("project-color", Choice { project_bars: true, layout: Layout::Studio, ..base.clone() }),
            ("project-gray", Choice { project_bars: false, layout: Layout::Studio, ..base.clone() }),
            ("effort-bars", Choice { effort_bars: true, ..base.clone() }),
            ("effort-word", Choice { effort_bars: false, ..base.clone() }),
            ("ring-on", Choice { context_ring: true, ..base.clone() }),
            ("ring-off", Choice { context_ring: false, ..base.clone() }),
        ];
        for (name, choice) in shots {
            let (mut app, _wire) = busy();
            app.conversation.usage = Some((84_000, 200_000));
            app.stored.look = choice;
            crate::look::choose(app.stored.look.clone());
            crate::theme::install(&app.ctx);
            let ctx = app.ctx.clone();
            let picture = Camera::default().take(&ctx, size, 1.0, 8, |ui| app.window(ui));
            save(&picture, name);
        }
    }
}
