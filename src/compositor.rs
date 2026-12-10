//! The desktop compositor, shared by everything Limani has it draw: the genie and the Dock's
//! glass. A thread can have only one dispatcher queue, so both use this one.

use std::cell::OnceCell;

use windows::System::DispatcherQueueController;
use windows::UI::Composition::Compositor;
use windows::Win32::System::WinRT::{
    CreateDispatcherQueueController, DQTAT_COM_NONE, DQTYPE_THREAD_CURRENT, DispatcherQueueOptions,
};

thread_local! {
    /// The compositor needs a dispatcher queue on its thread, kept as long as it is.
    static SHARED: OnceCell<Option<(Compositor, DispatcherQueueController)>> =
        const { OnceCell::new() };
}

/// The compositor for this thread, made the first time it's asked for.
pub fn get() -> windows::core::Result<Compositor> {
    SHARED.with(|shared| {
        shared
            .get_or_init(|| {
                let queue = unsafe {
                    CreateDispatcherQueueController(DispatcherQueueOptions {
                        dwSize: size_of::<DispatcherQueueOptions>() as u32,
                        threadType: DQTYPE_THREAD_CURRENT,
                        apartmentType: DQTAT_COM_NONE,
                    })
                }
                .ok()?;
                Some((Compositor::new().ok()?, queue))
            })
            .as_ref()
            .map(|(compositor, _)| compositor.clone())
            .ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))
    })
}
