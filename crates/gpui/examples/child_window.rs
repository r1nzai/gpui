//! A child window of the app's own, under what GPUI draws, on Windows.
//!
//! Things to try:
//! - The plain green in the middle is the child window, showing where GPUI draws nothing. The
//!   card and the bar are GPUI's, over it, and take the pointer.
//! - Resize the window, maximize it, go full screen: the green keeps to its place.
//! - Take the child window away: the desktop shows through, blurred with "Blurred".
//! - "Opaque" covers the child window: an opaque window fills everything it doesn't draw.

#[cfg(target_os = "windows")]
mod example {
    use gpui::{
        App, Bounds, Context, Pixels, SharedString, Window, WindowBackgroundAppearance,
        WindowBounds, WindowOptions, canvas, div, prelude::*, px, rgb, rgba, size,
    };
    use raw_window_handle::RawWindowHandle;
    use windows::{
        Win32::{
            Foundation::{HMODULE, HWND},
            Graphics::{
                Direct3D::D3D_DRIVER_TYPE_HARDWARE,
                Direct3D11::{
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice,
                    ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
                },
                Dxgi::{
                    Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC},
                    CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, DXGI_PRESENT,
                    DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                    DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIFactory2, IDXGISwapChain1,
                },
            },
            UI::WindowsAndMessaging::{
                CreateWindowExW, DestroyWindow, SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos,
                WINDOW_EX_STYLE, WS_CHILD, WS_DISABLED, WS_VISIBLE,
            },
        },
        core::{Result, w},
    };

    /// A child window filled with one color by Direct3D, as a video player fills its own.
    struct Child {
        hwnd: HWND,
        device: ID3D11Device,
        context: ID3D11DeviceContext,
        swap_chain: IDXGISwapChain1,
        placed: Option<Bounds<i32>>,
    }

    impl Child {
        fn new(parent: HWND) -> Result<Self> {
            unsafe {
                // Disabled, it leaves the pointer to its parent: what's drawn over it is GPUI's.
                let hwnd = CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    w!("STATIC"),
                    None,
                    WS_CHILD | WS_VISIBLE | WS_DISABLED,
                    0,
                    0,
                    1,
                    1,
                    Some(parent),
                    None,
                    None,
                    None,
                )?;
                let (mut device, mut context) = (None, None);
                D3D11CreateDevice(
                    None,
                    D3D_DRIVER_TYPE_HARDWARE,
                    HMODULE::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    None,
                    D3D11_SDK_VERSION,
                    Some(&mut device),
                    None,
                    Some(&mut context),
                )?;
                let device: ID3D11Device = device.expect("a device");
                let factory: IDXGIFactory2 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;
                let description = DXGI_SWAP_CHAIN_DESC1 {
                    Width: 1,
                    Height: 1,
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                    BufferCount: 2,
                    SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                    ..Default::default()
                };
                let swap_chain =
                    factory.CreateSwapChainForHwnd(&device, hwnd, &description, None, None)?;
                Ok(Self {
                    hwnd,
                    device,
                    context: context.expect("a context"),
                    swap_chain,
                    placed: None,
                })
            }
        }

        /// Moves it to `to`, in device pixels, and fills it.
        fn place(&mut self, to: Bounds<i32>) -> Result<()> {
            if self.placed == Some(to) {
                return Ok(());
            }
            let (width, height) = (to.size.width.max(1), to.size.height.max(1));
            unsafe {
                SetWindowPos(
                    self.hwnd,
                    None,
                    to.origin.x,
                    to.origin.y,
                    width,
                    height,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                )?;
                self.swap_chain.ResizeBuffers(
                    0,
                    width as u32,
                    height as u32,
                    DXGI_FORMAT_B8G8R8A8_UNORM,
                    DXGI_SWAP_CHAIN_FLAG(0),
                )?;
                let buffer: ID3D11Texture2D = self.swap_chain.GetBuffer(0)?;
                let mut target = None;
                self.device
                    .CreateRenderTargetView(&buffer, None, Some(&mut target))?;
                let target = target.expect("a target");
                self.context
                    .ClearRenderTargetView(&target, &[0.1, 0.6, 0.3, 1.0]);
                self.swap_chain.Present(1, DXGI_PRESENT(0)).ok()?;
            }
            self.placed = Some(to);
            Ok(())
        }
    }

    impl Drop for Child {
        fn drop(&mut self) {
            // Gone already if its parent was closed.
            unsafe { DestroyWindow(self.hwnd).ok() };
        }
    }

    struct Example {
        child: Option<Child>,
        clicks: usize,
    }

    fn hwnd(window: &Window) -> Option<HWND> {
        match raw_window_handle::HasWindowHandle::window_handle(window)
            .ok()?
            .as_raw()
        {
            RawWindowHandle::Win32(handle) => Some(HWND(handle.hwnd.get() as _)),
            _ => None,
        }
    }

    impl Example {
        fn toggle(&mut self, window: &Window) {
            self.child = match self.child.take() {
                Some(_) => None,
                None => hwnd(window).and_then(|parent| {
                    Child::new(parent)
                        .inspect_err(|error| eprintln!("no child window: {error}"))
                        .ok()
                }),
            };
        }

        fn place(&mut self, bounds: Bounds<Pixels>, window: &Window) {
            let scale = window.scale_factor();
            let device = |v: Pixels| (f32::from(v) * scale).round() as i32;
            let to = bounds.map(device);
            if let Some(Err(error)) = self.child.as_mut().map(|child| child.place(to)) {
                eprintln!("the child window wasn't placed: {error}");
            }
        }
    }

    fn button(
        id: &'static str,
        label: impl Into<SharedString>,
        on_click: impl Fn(&mut Window, &mut App) + 'static,
    ) -> impl IntoElement {
        div()
            .id(id)
            .px_3()
            .py_1()
            .rounded_md()
            .bg(rgb(0x3a3a46))
            .hover(|style| style.bg(rgb(0x50505f)))
            .cursor_pointer()
            .child(label.into())
            .on_click(move |_, window, cx| on_click(window, cx))
    }

    impl Render for Example {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let this = cx.entity();
            let appearance = |background: WindowBackgroundAppearance| {
                move |window: &mut Window, _: &mut App| window.set_background_appearance(background)
            };
            let (toggles, clicks, places) = (this.clone(), this.clone(), this.clone());
            let bar = div()
                .flex()
                .gap_2()
                .p_2()
                .bg(rgb(0x1c1c22))
                .child(button(
                    "child",
                    if self.child.is_some() {
                        "Take the child window away"
                    } else {
                        "Add the child window"
                    },
                    move |window, cx| {
                        toggles.update(cx, |this, cx| {
                            this.toggle(window);
                            cx.notify();
                        })
                    },
                ))
                .child(button(
                    "transparent",
                    "Transparent",
                    appearance(WindowBackgroundAppearance::Transparent),
                ))
                .child(button(
                    "blurred",
                    "Blurred",
                    appearance(WindowBackgroundAppearance::Blurred),
                ))
                .child(button(
                    "opaque",
                    "Opaque",
                    appearance(WindowBackgroundAppearance::Opaque),
                ))
                .child(button("fullscreen", "Full screen", |window, _| {
                    window.toggle_fullscreen()
                }));
            let card = div()
                .absolute()
                .left_8()
                .bottom_8()
                .p_4()
                .flex()
                .flex_col()
                .gap_2()
                .rounded_xl()
                .bg(rgba(0x1c1c22cc))
                .child("Drawn by GPUI, over the child window, 80% opaque")
                .child(button(
                    "click",
                    format!("Clicked {} times", self.clicks),
                    move |_, cx| {
                        clicks.update(cx, |this, cx| {
                            this.clicks += 1;
                            cx.notify();
                        })
                    },
                ));
            div()
                .size_full()
                .flex()
                .flex_col()
                .text_color(rgb(0xffffff))
                .text_sm()
                .child(bar)
                .child(
                    // Nothing is drawn here but the card.
                    div()
                        .flex_1()
                        .relative()
                        .child(
                            canvas(
                                move |bounds, window, cx| {
                                    places.update(cx, |this, _| this.place(bounds, window))
                                },
                                |_, _, _, _| {},
                            )
                            .size_full(),
                        )
                        .child(card),
                )
                .child(div().h_10().p_2().bg(rgb(0x1c1c22)).child("The end"))
        }
    }

    pub(super) fn run() {
        gpui_platform::application().run(|cx: &mut App| {
            let bounds = Bounds::centered(None, size(px(900.0), px(600.0)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_background: WindowBackgroundAppearance::Transparent,
                ..Default::default()
            };
            cx.open_window(options, |window, cx| {
                cx.new(|_| {
                    let mut example = Example {
                        child: None,
                        clicks: 0,
                    };
                    example.toggle(window);
                    example
                })
            })
            .detach_and_log_err(cx);
            cx.activate(true);
        });
    }
}

fn main() {
    #[cfg(target_os = "windows")]
    example::run();
    #[cfg(not(target_os = "windows"))]
    eprintln!("This example is for Windows.");
}
