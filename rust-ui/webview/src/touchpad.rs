//! Two fingers on the touchpad, read as Chrome does it (`direct_manipulation_helper_win.cc`): Windows moves a page that
//! nobody sees, and what is on the screen makes the same steps. So the speed and the gliding are those of Windows. The
//! messages of a wheel, which Windows sends otherwise, are coarse and have another speed.

use crate::fingers::{Fingers, Phase, Track};
use std::cell::Cell;
use std::rc::Rc;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::DirectManipulation::*;
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Input::Pointer::GetPointerType;
use windows::Win32::UI::WindowsAndMessaging::{GetClientRect, POINTER_INPUT_TYPE, PT_TOUCHPAD};
use windows::core::{Ref, Result, implement};

/// What Windows tells and what the window asks for. It is only copied, so a call back in the middle of a call is fine.
#[derive(Default)]
struct Shared {
    track: Cell<Track>,
    size: Cell<[i32; 2]>,
}

impl Shared {
    fn change<T>(&self, change: impl FnOnce(&mut Track) -> T) -> T {
        let mut track = self.track.get();
        let answer = change(&mut track);
        self.track.set(track);
        answer
    }
}

pub struct Touchpad {
    window: HWND,
    manager: IDirectManipulationManager,
    updates: IDirectManipulationUpdateManager,
    viewport: IDirectManipulationViewport,
    listener: u32,
    shared: Rc<Shared>,
}

impl Touchpad {
    pub fn new(window: HWND) -> Result<Self> {
        // SAFETY: the window belongs to this thread, and all of this stays on it.
        unsafe {
            let manager: IDirectManipulationManager =
                CoCreateInstance(&DirectManipulationManager, None, CLSCTX_INPROC_SERVER)?;
            let updates: IDirectManipulationUpdateManager = manager.GetUpdateManager()?;
            let viewport: IDirectManipulationViewport = manager.CreateViewport(None, window)?;
            let shared = Rc::new(Shared::default());
            match begin(window, &manager, &viewport, &shared) {
                Ok(listener) => {
                    let _ = updates.Update(None);
                    Ok(Touchpad { window, manager, updates, viewport, listener, shared })
                }
                Err(error) => {
                    let _ = viewport.Abandon();
                    let _ = manager.Deactivate(window);
                    Err(error)
                }
            }
        }
    }

    /// Fingers came down over the window. From now on Windows sends no wheel for them.
    pub fn contact(&self, pointer: u32) {
        let mut kind = POINTER_INPUT_TYPE::default();
        // SAFETY: the first call writes to `kind`, and the second takes any number.
        unsafe {
            if GetPointerType(pointer, &mut kind).is_ok() && kind == PT_TOUCHPAD {
                let _ = self.viewport.SetContact(pointer);
            }
        }
    }

    /// To be asked once for each picture.
    pub fn look(&self) -> Fingers {
        let mut room = RECT::default();
        // SAFETY: the window is there while it is drawn. The calls back only change what is in `shared`.
        unsafe {
            if GetClientRect(self.window, &mut room).is_ok() {
                let size = [room.right, room.bottom];
                if size != self.shared.size.get() && size[0] > 0 && size[1] > 0 {
                    let _ = self.viewport.Stop();
                    if self.viewport.SetViewportRect(&room).is_ok() {
                        self.shared.size.set(size);
                    }
                }
            }
            if self.shared.track.get().is_busy() {
                let _ = self.updates.Update(None);
            }
        }
        self.shared.change(Track::take)
    }
}

impl Drop for Touchpad {
    fn drop(&mut self) {
        // SAFETY: nothing is used after this. A window that is gone already only makes a call fail.
        unsafe {
            let _ = self.viewport.Stop();
            let _ = self.viewport.RemoveEventHandler(self.listener);
            let _ = self.viewport.Abandon();
            let _ = self.manager.Deactivate(self.window);
        }
    }
}

/// # Safety
/// To be called on the thread of the window.
unsafe fn begin(
    window: HWND,
    manager: &IDirectManipulationManager,
    viewport: &IDirectManipulationViewport,
    shared: &Rc<Shared>,
) -> Result<u32> {
    let size = [1000, 1000];
    shared.size.set(size);
    // SAFETY: as above.
    unsafe {
        viewport.ActivateConfiguration(
            DIRECTMANIPULATION_CONFIGURATION_INTERACTION
                | DIRECTMANIPULATION_CONFIGURATION_TRANSLATION_X
                | DIRECTMANIPULATION_CONFIGURATION_TRANSLATION_Y
                | DIRECTMANIPULATION_CONFIGURATION_TRANSLATION_INERTIA
                | DIRECTMANIPULATION_CONFIGURATION_RAILS_X
                | DIRECTMANIPULATION_CONFIGURATION_RAILS_Y
                | DIRECTMANIPULATION_CONFIGURATION_SCALING,
        )?;
        viewport.SetViewportOptions(DIRECTMANIPULATION_VIEWPORT_OPTIONS_MANUALUPDATE)?;
        viewport.SetViewportRect(&RECT { left: 0, top: 0, right: size[0], bottom: size[1] })?;
        let listener: IDirectManipulationViewportEventHandler = Listener { window, shared: shared.clone() }.into();
        let listener = viewport.AddEventHandler(Some(window), &listener)?;
        manager.Activate(window)?;
        viewport.Enable()?;
        Ok(listener)
    }
}

#[implement(IDirectManipulationViewportEventHandler, IDirectManipulationInteractionEventHandler)]
struct Listener {
    window: HWND,
    shared: Rc<Shared>,
}

impl IDirectManipulationViewportEventHandler_Impl for Listener_Impl {
    fn OnViewportStatusChanged(
        &self,
        viewport: Ref<IDirectManipulationViewport>,
        current: DIRECTMANIPULATION_STATUS,
        _: DIRECTMANIPULATION_STATUS,
    ) -> Result<()> {
        let phase = match current {
            DIRECTMANIPULATION_RUNNING => Phase::Moves,
            DIRECTMANIPULATION_INERTIA => Phase::Glides,
            DIRECTMANIPULATION_READY => Phase::Rests,
            _ => return Ok(()),
        };
        if self.shared.change(|track| track.now(phase)) {
            let [width, height] = self.shared.size.get();
            // SAFETY: Windows gave the viewport for this call.
            unsafe { viewport.ok()?.ZoomToRect(0.0, 0.0, width as f32, height as f32, false)? };
        }
        Ok(())
    }

    fn OnViewportUpdated(&self, _: Ref<IDirectManipulationViewport>) -> Result<()> {
        Ok(())
    }

    fn OnContentUpdated(
        &self,
        _: Ref<IDirectManipulationViewport>,
        content: Ref<IDirectManipulationContent>,
    ) -> Result<()> {
        let mut place = [0.0; 6];
        // SAFETY: Windows gave the content for this call, and writes six numbers.
        unsafe { content.ok()?.GetContentTransform(&mut place)? };
        self.shared.change(|track| track.page_moved(place[0], [place[4], place[5]]));
        Ok(())
    }
}

impl IDirectManipulationInteractionEventHandler_Impl for Listener_Impl {
    fn OnInteraction(
        &self,
        _: Ref<IDirectManipulationViewport2>,
        interaction: DIRECTMANIPULATION_INTERACTION_TYPE,
    ) -> Result<()> {
        match interaction {
            DIRECTMANIPULATION_INTERACTION_BEGIN => self.shared.change(|track| track.touched = true),
            DIRECTMANIPULATION_INTERACTION_END => self.shared.change(|track| track.touched = false),
            _ => return Ok(()),
        }
        // The next picture asks how far they are.
        // SAFETY: a window that is gone only makes this fail.
        let _ = unsafe { InvalidateRect(Some(self.window), None, false) };
        Ok(())
    }
}
