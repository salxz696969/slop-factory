//! What is behind a dialog, blurred, added for Slop Factory. A mesh with the texture `behind(key)` shows a small picture of all
//! that was painted before it. The picture is taken when the key is new or the window has another size, not each time.

#![expect(unsafe_code)]

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use glow::HasContext as _;

const FIRST: u64 = 1 << 62;
/// Each side of the picture has so much fewer pixels: nobody sees it once it is blurred.
const SMALLER: u32 = 4;
/// How far the light goes, in points: `blur(4px)` behind the dialogs of the web app.
pub(crate) const WIDTH: f32 = 4.0;
/// The picture of a dialog that is gone goes with the next painting after this time.
const KEPT: Duration = Duration::from_secs(2);

/// Counts how often the window showed another part of itself.
static LOOK: AtomicU64 = AtomicU64::new(0);

/// The window shows another part of itself or a larger one, so pictures of it have to be taken again.
pub fn look_again() {
    LOOK.fetch_add(1, Ordering::Relaxed);
}

/// The texture that shows what is behind. Another dialog needs another key.
pub fn behind(key: u64) -> egui::TextureId {
    egui::TextureId::User(FIRST | (key >> 2))
}

pub(crate) fn is_behind(id: egui::TextureId) -> bool {
    matches!(id, egui::TextureId::User(id) if id & FIRST != 0)
}

struct Picture {
    id: egui::TextureId,
    /// The size of the window it shows.
    window: [u32; 2],
    look: u64,
    texture: glow::Texture,
    used: Instant,
}

pub(crate) struct Blur {
    program: glow::Program,
    vao: glow::VertexArray,
    frame: glow::Framebuffer,
    pictures: Vec<Picture>,
}

const VERTEX: &str = "
out vec2 v_at;
void main() {
    v_at = vec2(gl_VertexID == 1 ? 2.0 : 0.0, gl_VertexID == 2 ? 2.0 : 0.0);
    gl_Position = vec4(v_at * 2.0 - 1.0, 0.0, 1.0);
}";

const FRAGMENT: &str = "
in vec2 v_at;
out vec4 f_color;
uniform sampler2D u_picture;
uniform vec2 u_step;
uniform float u_width;
void main() {
    vec3 sum = vec3(0.0);
    float all = 0.0;
    for (int place = -8; place <= 8; place++) {
        float away = float(place) / u_width;
        float share = exp(-0.5 * away * away);
        sum += share * texture(u_picture, clamp(v_at + u_step * float(place), 0.0, 1.0)).rgb;
        all += share;
    }
    f_color = vec4(sum / all, 1.0);
}";

impl Blur {
    /// Nothing if the driver is too old. Then the window behind stays sharp.
    pub(crate) fn new(gl: &glow::Context) -> Option<Self> {
        let version = gl.version();
        if version.is_embedded || (version.major, version.minor) < (3, 3) {
            return None;
        }
        unsafe {
            let mut shaders = Vec::new();
            for (kind, source) in [(glow::VERTEX_SHADER, VERTEX), (glow::FRAGMENT_SHADER, FRAGMENT)] {
                let source = format!("#version 330\n{source}");
                shaders.extend(crate::misc_util::compile_shader(gl, kind, &source).ok());
            }
            let program = (shaders.len() == 2).then(|| crate::misc_util::link_program(gl, shaders.iter()).ok()).flatten();
            for shader in &shaders {
                gl.delete_shader(*shader);
            }
            let program = program?;
            let (vao, frame) = (gl.create_vertex_array().ok()?, gl.create_framebuffer().ok()?);
            Some(Self { program, vao, frame, pictures: Vec::new() })
        }
    }

    pub(crate) fn texture(&self, id: egui::TextureId) -> Option<glow::Texture> {
        self.pictures.iter().find(|it| it.id == id).map(|it| it.texture)
    }

    pub(crate) fn forget_old(&mut self, gl: &glow::Context) {
        self.pictures.retain(|it| {
            let stays = it.used.elapsed() < KEPT;
            if !stays {
                unsafe { gl.delete_texture(it.texture) };
            }
            stays
        });
    }

    /// Makes sure that the picture is there. Gives whether it changed the state of OpenGL.
    /// `width` is the blur in pixels, as CSS counts it.
    pub(crate) fn take(&mut self, gl: &glow::Context, id: egui::TextureId, window: [u32; 2], width: f32) -> bool {
        let look = LOOK.load(Ordering::Relaxed);
        if let Some(it) = self.pictures.iter_mut().find(|it| it.id == id) {
            it.used = Instant::now();
            if it.window == window && it.look == look {
                return false;
            }
        }
        self.pictures.retain(|it| {
            if it.id == id {
                unsafe { gl.delete_texture(it.texture) };
            }
            it.id != id
        });
        let size = window.map(|side| (side / SMALLER).max(1) as i32);
        let half = size.map(|side| side * 2);
        unsafe {
            let target = gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING);
            let make = |size: [i32; 2]| {
                let texture = gl.create_texture().ok()?;
                gl.bind_texture(glow::TEXTURE_2D, Some(texture));
                for (name, value) in [
                    (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
                    (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
                    (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                    (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
                ] {
                    gl.tex_parameter_i32(glow::TEXTURE_2D, name, value as i32);
                }
                let none = glow::PixelUnpackData::Slice(None);
                let (format, kind) = (glow::RGBA, glow::UNSIGNED_BYTE);
                gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, size[0], size[1], 0, format, kind, none);
                Some(texture)
            };
            let made = [make(half), make(size), make(size)];
            let [Some(first), Some(second), Some(last)] = made else {
                for texture in made.into_iter().flatten() {
                    gl.delete_texture(texture);
                }
                return true;
            };
            let draw_to = |texture| {
                let (kind, place) = (glow::DRAW_FRAMEBUFFER, glow::COLOR_ATTACHMENT0);
                gl.bind_framebuffer(kind, Some(self.frame));
                gl.framebuffer_texture_2d(kind, place, glow::TEXTURE_2D, Some(texture), 0);
            };
            gl.disable(glow::SCISSOR_TEST);
            gl.disable(glow::BLEND);
            // Half as large first, where each pixel is the middle of four.
            draw_to(first);
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, target);
            let [wide, high] = window.map(|side| side as i32);
            gl.blit_framebuffer(0, 0, wide, high, 0, 0, half[0], half[1], glow::COLOR_BUFFER_BIT, glow::LINEAR);
            gl.use_program(Some(self.program));
            gl.bind_vertex_array(Some(self.vao));
            gl.active_texture(glow::TEXTURE0);
            gl.viewport(0, 0, size[0], size[1]);
            let uniform = |name: &str| gl.get_uniform_location(self.program, name);
            gl.uniform_1_i32(uniform("u_picture").as_ref(), 0);
            gl.uniform_1_f32(uniform("u_width").as_ref(), (width / SMALLER as f32).max(0.5));
            let steps = [(first, second, [1.0 / size[0] as f32, 0.0]), (second, last, [0.0, 1.0 / size[1] as f32])];
            for (from, to, step) in steps {
                draw_to(to);
                gl.bind_texture(glow::TEXTURE_2D, Some(from));
                gl.uniform_2_f32(uniform("u_step").as_ref(), step[0], step[1]);
                gl.draw_arrays(glow::TRIANGLES, 0, 3);
            }
            gl.bind_framebuffer(glow::FRAMEBUFFER, target);
            gl.bind_vertex_array(None);
            gl.bind_texture(glow::TEXTURE_2D, None);
            gl.delete_texture(first);
            gl.delete_texture(second);
            self.pictures.push(Picture { id, window, look, texture: last, used: Instant::now() });
        }
        true
    }

    pub(crate) fn destroy(&mut self, gl: &glow::Context) {
        unsafe {
            for it in self.pictures.drain(..) {
                gl.delete_texture(it.texture);
            }
            gl.delete_program(self.program);
            gl.delete_vertex_array(self.vao);
            gl.delete_framebuffer(self.frame);
        }
    }
}
