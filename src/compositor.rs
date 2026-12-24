use crate::config::ScreenSide;
use crate::modes::{BackdropKind, BlurMode};
use windows::core::*;
use windows::Foundation::Numerics::{Matrix3x2, Vector2, Vector3};
use windows::Foundation::Size;
use windows::Graphics::DirectX::{DirectXAlphaMode, DirectXPixelFormat};
use windows::UI::Color;
use windows::UI::Composition::{
    CompositionColorBrush, CompositionDrawingSurface, CompositionGraphicsDevice,
    CompositionStretch, CompositionSurfaceBrush, Compositor, ContainerVisual,
    Desktop::DesktopWindowTarget, SpriteVisual,
};
use windows::Win32::Foundation::{BOOL, COLORREF, HWND, POINT, RECT};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_BEZIER_SEGMENT, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED,
    D2D1_FIGURE_END_CLOSED, D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap, ID2D1Device, ID2D1DeviceContext, ID2D1Factory1,
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_BITMAP_BRUSH_PROPERTIES1, D2D1_BITMAP_PROPERTIES1,
    D2D1_EXTEND_MODE_WRAP, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, IDWriteTextLayout1,
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_METRICS, DWRITE_TEXT_RANGE,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::WinRT::Composition::{
    ICompositionDrawingSurfaceInterop, ICompositorDesktopInterop, ICompositorInterop,
};
use windows::Win32::UI::WindowsAndMessaging::{
    SetLayeredWindowAttributes, SetWindowPos, ShowWindow, LWA_ALPHA, SWP_NOACTIVATE, SWP_NOREDRAW,
    SWP_NOZORDER, SW_HIDE, SW_SHOWNOACTIVATE,
};

#[repr(C)]
struct AccentPolicy {
    accent_state: u32,
    accent_flags: u32,
    gradient_color: u32,
    animation_id: u32,
}

#[repr(C)]
struct WindowCompositionAttribData {
    attrib: u32,
    pv_data: *mut core::ffi::c_void,
    cb_data: usize,
}

type SetWindowCompositionAttributeFn =
    unsafe extern "system" fn(HWND, *mut WindowCompositionAttribData) -> BOOL;

fn load_set_wca() -> Option<SetWindowCompositionAttributeFn> {
    unsafe {
        let user32 = GetModuleHandleW(w!("user32.dll")).ok()?;
        let proc = GetProcAddress(user32, s!("SetWindowCompositionAttribute"))?;
        Some(std::mem::transmute(proc))
    }
}

pub struct BlurCompositor {
    _compositor: Compositor,
    _target: DesktopWindowTarget,
    d2d_factory: ID2D1Factory1,
    _d2d_device: ID2D1Device,
    dwrite_factory: IDWriteFactory,
    _gfx_device: CompositionGraphicsDevice,

    root: ContainerVisual,
    backdrop_group: ContainerVisual,
    tint_visual: SpriteVisual,
    grain_visual: SpriteVisual,
    bar_visual: SpriteVisual,
    pill_visual: SpriteVisual,

    tint_brush: CompositionColorBrush,
    _grain_brush: CompositionSurfaceBrush,
    grain_surface: CompositionDrawingSurface,
    bar_surface: CompositionDrawingSurface,
    pill_surface: CompositionDrawingSurface,

    set_wca: Option<SetWindowCompositionAttributeFn>,
    last_backdrop_kind: Option<BackdropKind>,
    last_bd_alpha: Option<u8>,
    last_bd_visible: bool,
    last_bd_rect: RECT,
    bar_is_horizontal: bool,

    mon_left: i32,
    mon_top: i32,
    width: f32,
    height: f32,
    scale: f32,
    strip_thickness: f32,
    pill_w: f32,
    pill_h: f32,
    last_pill_text: String,
}

impl BlurCompositor {
    pub fn new(
        overlay_hwnd: HWND,
        mon_left: i32,
        mon_top: i32,
        width: f32,
        height: f32,
        scale: f32,
        horizontal: bool,
    ) -> Result<Self> {
        let compositor = Compositor::new()?;
        let desktop_interop: ICompositorDesktopInterop = compositor.cast()?;
        let target = unsafe { desktop_interop.CreateDesktopWindowTarget(overlay_hwnd, true)? };

        let d3d_device = create_d3d11_device()?;
        let dxgi_device: IDXGIDevice = d3d_device.cast()?;
        let d2d_factory: ID2D1Factory1 =
            unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
        let d2d_device = unsafe { d2d_factory.CreateDevice(&dxgi_device)? };
        let dwrite_factory: IDWriteFactory =
            unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };

        let comp_interop: ICompositorInterop = compositor.cast()?;
        let gfx_device = unsafe { comp_interop.CreateGraphicsDevice(&d2d_device)? };

        let tint_brush = compositor.CreateColorBrush()?;

        let root = compositor.CreateContainerVisual()?;
        root.SetSize(Vector2::new(width, height))?;
        target.SetRoot(&root)?;

        let backdrop_group = compositor.CreateContainerVisual()?;
        backdrop_group.SetSize(Vector2::new(width * 0.3, height))?;
        let clip = compositor.CreateInsetClip()?;
        backdrop_group.SetClip(&clip)?;

        let tint_visual = compositor.CreateSpriteVisual()?;
        tint_visual.SetSize(Vector2::new(width, height))?;
        tint_visual.SetBrush(&tint_brush)?;

        let grain_surface = gfx_device.CreateDrawingSurface(
            Size {
                Width: width.max(1.0),
                Height: height.max(1.0),
            },
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            DirectXAlphaMode::Premultiplied,
        )?;
        let grain_brush = compositor.CreateSurfaceBrushWithSurface(&grain_surface)?;
        grain_brush.SetStretch(CompositionStretch::None)?;
        let grain_visual = compositor.CreateSpriteVisual()?;
        grain_visual.SetSize(Vector2::new(width, height))?;
        grain_visual.SetBrush(&grain_brush)?;
        grain_visual.SetIsVisible(false)?;

        backdrop_group.Children()?.InsertAtTop(&tint_visual)?;
        backdrop_group.Children()?.InsertAtTop(&grain_visual)?;

        let strip_thickness = (160.0 * scale).ceil();
        let (bar_w, bar_h) = if horizontal {
            (width.max(1.0), strip_thickness)
        } else {
            (strip_thickness, height.max(1.0))
        };
        let bar_surface = gfx_device.CreateDrawingSurface(
            Size {
                Width: bar_w,
                Height: bar_h,
            },
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            DirectXAlphaMode::Premultiplied,
        )?;
        let bar_brush = compositor.CreateSurfaceBrushWithSurface(&bar_surface)?;
        bar_brush.SetStretch(CompositionStretch::None)?;
        let bar_visual = compositor.CreateSpriteVisual()?;
        bar_visual.SetSize(Vector2::new(bar_w, bar_h))?;
        bar_visual.SetBrush(&bar_brush)?;

        let pill_w = (220.0 * scale).ceil();
        let pill_h = (36.0 * scale).ceil();
        let pill_surface = gfx_device.CreateDrawingSurface(
            Size {
                Width: pill_w,
                Height: pill_h,
            },
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            DirectXAlphaMode::Premultiplied,
        )?;
        let pill_brush = compositor.CreateSurfaceBrushWithSurface(&pill_surface)?;
        pill_brush.SetStretch(CompositionStretch::None)?;
        let pill_visual = compositor.CreateSpriteVisual()?;
        pill_visual.SetSize(Vector2::new(pill_w, pill_h))?;
        pill_visual.SetOffset(Vector3::new(
            (width - pill_w) * 0.5,
            height - 18.0 * scale - pill_h,
            0.0,
        ))?;
        pill_visual.SetBrush(&pill_brush)?;
        pill_visual.SetOpacity(0.0)?;

        root.Children()?.InsertAtTop(&backdrop_group)?;
        root.Children()?.InsertAtTop(&bar_visual)?;
        root.Children()?.InsertAtTop(&pill_visual)?;

        let this = Self {
            _compositor: compositor,
            _target: target,
            d2d_factory,
            _d2d_device: d2d_device,
            dwrite_factory,
            _gfx_device: gfx_device,
            root,
            backdrop_group,
            tint_visual,
            grain_visual,
            bar_visual,
            pill_visual,
            tint_brush,
            _grain_brush: grain_brush,
            grain_surface,
            bar_surface,
            pill_surface,
            set_wca: load_set_wca(),
            last_backdrop_kind: None,
            last_bd_alpha: None,
            last_bd_visible: false,
            last_bd_rect: RECT::default(),
            bar_is_horizontal: horizontal,
            mon_left,
            mon_top,
            width,
            height,
            scale,
            strip_thickness,
            pill_w,
            pill_h,
            last_pill_text: String::new(),
        };
        this.fill_acrylic_grain()?;
        Ok(this)
    }

    pub fn resize(
        &mut self,
        mon_left: i32,
        mon_top: i32,
        width: f32,
        height: f32,
        scale: f32,
        horizontal: bool,
    ) -> Result<()> {
        self.mon_left = mon_left;
        self.mon_top = mon_top;
        self.width = width.max(1.0);
        self.height = height.max(1.0);
        self.scale = scale.max(1.0);
        self.strip_thickness = (160.0 * self.scale).ceil();
        self.pill_w = (220.0 * self.scale).ceil();
        self.pill_h = (36.0 * self.scale).ceil();
        self.bar_is_horizontal = horizontal;
        self.last_bd_rect = RECT::default();
        self.last_bd_alpha = None;

        self.root.SetSize(Vector2::new(self.width, self.height))?;
        self.tint_visual
            .SetSize(Vector2::new(self.width, self.height))?;
        self.grain_visual
            .SetSize(Vector2::new(self.width, self.height))?;
        self.grain_surface.Resize(windows::Graphics::SizeInt32 {
            Width: self.width as i32,
            Height: self.height as i32,
        })?;

        let (bar_w, bar_h) = if horizontal {
            (self.width, self.strip_thickness)
        } else {
            (self.strip_thickness, self.height)
        };
        self.bar_surface.Resize(windows::Graphics::SizeInt32 {
            Width: bar_w as i32,
            Height: bar_h as i32,
        })?;
        self.bar_visual.SetSize(Vector2::new(bar_w, bar_h))?;

        self.pill_surface.Resize(windows::Graphics::SizeInt32 {
            Width: self.pill_w as i32,
            Height: self.pill_h as i32,
        })?;
        self.pill_visual
            .SetSize(Vector2::new(self.pill_w, self.pill_h))?;
        self.pill_visual.SetOffset(Vector3::new(
            (self.width - self.pill_w) * 0.5,
            self.height - 18.0 * self.scale - self.pill_h,
            0.0,
        ))?;

        self.fill_acrylic_grain()?;
        if !self.last_pill_text.is_empty() {
            let txt = self.last_pill_text.clone();
            self.draw_pill_text(&txt)?;
        }
        Ok(())
    }

    pub fn ensure_bar_orientation(&mut self, horizontal: bool) -> Result<()> {
        if self.bar_is_horizontal == horizontal {
            return Ok(());
        }
        self.bar_is_horizontal = horizontal;
        let (bar_w, bar_h) = if horizontal {
            (self.width, self.strip_thickness)
        } else {
            (self.strip_thickness, self.height)
        };
        self.bar_surface.Resize(windows::Graphics::SizeInt32 {
            Width: bar_w as i32,
            Height: bar_h as i32,
        })?;
        self.bar_visual.SetSize(Vector2::new(bar_w, bar_h))?;
        Ok(())
    }

    /// Updates both the DWM live-blur `backdrop_hwnd` and the Direct2D tint/grain overlay layer.
    pub fn update_backdrop(
        &mut self,
        backdrop_hwnd: HWND,
        overlay_enabled: bool,
        peeking: bool,
        mode: BlurMode,
        intensity: f32,
        line_pos: f32,
        side: ScreenSide,
    ) -> Result<()> {
        if !overlay_enabled || peeking {
            self.backdrop_group.SetIsVisible(false)?;
            if self.last_bd_visible {
                unsafe {
                    let _ = ShowWindow(backdrop_hwnd, SW_HIDE);
                }
                self.last_bd_visible = false;
            }
            return Ok(());
        }

        self.backdrop_group.SetIsVisible(true)?;
        let (x, y, w, h) = match side {
            ScreenSide::Left => (0.0, 0.0, line_pos.clamp(0.0, self.width), self.height),
            ScreenSide::Right => {
                let cx = line_pos.clamp(0.0, self.width);
                (cx, 0.0, (self.width - cx).max(0.0), self.height)
            }
            ScreenSide::Top => (0.0, 0.0, self.width, line_pos.clamp(0.0, self.height)),
            ScreenSide::Bottom => {
                let cy = line_pos.clamp(0.0, self.height);
                (0.0, cy, self.width, (self.height - cy).max(0.0))
            }
        };

        self.backdrop_group.SetOffset(Vector3::new(x, y, 0.0))?;
        self.backdrop_group.SetSize(Vector2::new(w, h))?;
        self.grain_visual.SetOffset(Vector3::new(-x, -y, 0.0))?;

        let params = mode.params(intensity);
        let want_dwm =
            params.backdrop != BackdropKind::None && params.blur_alpha > 0 && w >= 1.0 && h >= 1.0;

        if want_dwm {
            if self.last_backdrop_kind != Some(params.backdrop) {
                self.apply_accent(backdrop_hwnd, params.backdrop);
                self.last_backdrop_kind = Some(params.backdrop);
            }
            if self.last_bd_alpha != Some(params.blur_alpha) {
                unsafe {
                    let _ = SetLayeredWindowAttributes(
                        backdrop_hwnd,
                        COLORREF(0),
                        params.blur_alpha,
                        LWA_ALPHA,
                    );
                }
                self.last_bd_alpha = Some(params.blur_alpha);
            }
            let new_rect = RECT {
                left: self.mon_left + x.round() as i32,
                top: self.mon_top + y.round() as i32,
                right: self.mon_left + (x + w).round() as i32,
                bottom: self.mon_top + (y + h).round() as i32,
            };
            if new_rect != self.last_bd_rect {
                let rw = (new_rect.right - new_rect.left).max(1);
                let rh = (new_rect.bottom - new_rect.top).max(1);
                unsafe {
                    let _ = SetWindowPos(
                        backdrop_hwnd,
                        HWND::default(),
                        new_rect.left,
                        new_rect.top,
                        rw,
                        rh,
                        SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOREDRAW,
                    );
                }
                self.last_bd_rect = new_rect;
            }
            if !self.last_bd_visible {
                unsafe {
                    let _ = ShowWindow(backdrop_hwnd, SW_SHOWNOACTIVATE);
                }
                self.last_bd_visible = true;
            }
        } else if self.last_bd_visible {
            unsafe {
                let _ = ShowWindow(backdrop_hwnd, SW_HIDE);
            }
            self.last_bd_visible = false;
        }

        let (r, g, b, a_f) = params.tint_rgba;
        let a = (a_f.clamp(0.0, 1.0) * 255.0).round() as u8;
        self.tint_brush.SetColor(Color {
            A: a,
            R: r,
            G: g,
            B: b,
        })?;

        self.grain_visual.SetIsVisible(params.grain_opacity > 0.0)?;
        if params.grain_opacity > 0.0 {
            self.grain_visual.SetOpacity(params.grain_opacity)?;
        }
        Ok(())
    }

    pub fn hide_native_backdrop(&mut self, backdrop_hwnd: HWND) {
        if self.last_bd_visible {
            unsafe {
                let _ = ShowWindow(backdrop_hwnd, SW_HIDE);
            }
            self.last_bd_visible = false;
        }
    }

    fn apply_accent(&self, hwnd: HWND, kind: BackdropKind) {
        let Some(set_wca) = self.set_wca else {
            return;
        };
        let (state, color) = match kind {
            BackdropKind::None => (0u32, 0u32),
            BackdropKind::BlurBehind => (3u32, 0u32),
            BackdropKind::Acrylic { abgr_tint } => (4u32, abgr_tint),
        };
        let mut policy = AccentPolicy {
            accent_state: state,
            accent_flags: 0, // critical on Win11 26300 for clean linear transparency
            gradient_color: color,
            animation_id: 0,
        };
        let mut data = WindowCompositionAttribData {
            attrib: 19, // WCA_ACCENT_POLICY
            pv_data: &mut policy as *mut _ as *mut _,
            cb_data: std::mem::size_of::<AccentPolicy>(),
        };
        unsafe {
            let _ = set_wca(hwnd, &mut data);
        }
    }

    pub fn update_bar(
        &mut self,
        horizontal: bool,
        line_pos: f32,
        blob_pos: f32,
        blob_w: f32,
        blob_h: f32,
        blob_dir: i32,
        alpha: f32,
    ) -> Result<()> {
        self.ensure_bar_orientation(horizontal)?;

        if horizontal {
            self.bar_visual
                .SetOffset(Vector3::new(0.0, line_pos - self.strip_thickness * 0.5, 0.0))?;
        } else {
            self.bar_visual
                .SetOffset(Vector3::new(line_pos - self.strip_thickness * 0.5, 0.0, 0.0))?;
        }

        let local_l = self.strip_thickness * 0.5;
        let hw = 1.0 * self.scale;
        let hh = blob_h * 0.5;
        let bw = blob_w.max(0.0);

        let geom = unsafe { self.d2d_factory.CreatePathGeometry()? };
        let sink = unsafe { geom.Open()? };
        unsafe {
            if !horizontal {
                if bw < 0.5 * self.scale {
                    sink.BeginFigure(
                        D2D_POINT_2F {
                            x: local_l - hw,
                            y: 0.0,
                        },
                        D2D1_FIGURE_BEGIN_FILLED,
                    );
                    sink.AddLines(&[
                        D2D_POINT_2F {
                            x: local_l + hw,
                            y: 0.0,
                        },
                        D2D_POINT_2F {
                            x: local_l + hw,
                            y: self.height,
                        },
                        D2D_POINT_2F {
                            x: local_l - hw,
                            y: self.height,
                        },
                    ]);
                } else {
                    let sign = if blob_dir >= 0 { 1.0 } else { -1.0 };
                    let edge = local_l + sign * hw;
                    let opp = local_l - sign * hw;
                    let tip = edge + sign * bw;
                    sink.BeginFigure(D2D_POINT_2F { x: opp, y: 0.0 }, D2D1_FIGURE_BEGIN_FILLED);
                    sink.AddLines(&[
                        D2D_POINT_2F { x: edge, y: 0.0 },
                        D2D_POINT_2F {
                            x: edge,
                            y: blob_pos - hh,
                        },
                    ]);
                    sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                        point1: D2D_POINT_2F {
                            x: edge,
                            y: blob_pos - hh * 0.4,
                        },
                        point2: D2D_POINT_2F {
                            x: tip,
                            y: blob_pos - hh * 0.5,
                        },
                        point3: D2D_POINT_2F {
                            x: tip,
                            y: blob_pos,
                        },
                    });
                    sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                        point1: D2D_POINT_2F {
                            x: tip,
                            y: blob_pos + hh * 0.5,
                        },
                        point2: D2D_POINT_2F {
                            x: edge,
                            y: blob_pos + hh * 0.4,
                        },
                        point3: D2D_POINT_2F {
                            x: edge,
                            y: blob_pos + hh,
                        },
                    });
                    sink.AddLines(&[
                        D2D_POINT_2F {
                            x: edge,
                            y: self.height,
                        },
                        D2D_POINT_2F {
                            x: opp,
                            y: self.height,
                        },
                    ]);
                }
            } else if bw < 0.5 * self.scale {
                sink.BeginFigure(
                    D2D_POINT_2F {
                        x: 0.0,
                        y: local_l - hw,
                    },
                    D2D1_FIGURE_BEGIN_FILLED,
                );
                sink.AddLines(&[
                    D2D_POINT_2F {
                        x: self.width,
                        y: local_l - hw,
                    },
                    D2D_POINT_2F {
                        x: self.width,
                        y: local_l + hw,
                    },
                    D2D_POINT_2F {
                        x: 0.0,
                        y: local_l + hw,
                    },
                ]);
            } else {
                let sign = if blob_dir >= 0 { 1.0 } else { -1.0 };
                let edge = local_l + sign * hw;
                let opp = local_l - sign * hw;
                let tip = edge + sign * bw;
                sink.BeginFigure(D2D_POINT_2F { x: 0.0, y: opp }, D2D1_FIGURE_BEGIN_FILLED);
                sink.AddLines(&[
                    D2D_POINT_2F { x: 0.0, y: edge },
                    D2D_POINT_2F {
                        x: blob_pos - hh,
                        y: edge,
                    },
                ]);
                sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: D2D_POINT_2F {
                        x: blob_pos - hh * 0.4,
                        y: edge,
                    },
                    point2: D2D_POINT_2F {
                        x: blob_pos - hh * 0.5,
                        y: tip,
                    },
                    point3: D2D_POINT_2F {
                        x: blob_pos,
                        y: tip,
                    },
                });
                sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: D2D_POINT_2F {
                        x: blob_pos + hh * 0.5,
                        y: tip,
                    },
                    point2: D2D_POINT_2F {
                        x: blob_pos + hh * 0.4,
                        y: edge,
                    },
                    point3: D2D_POINT_2F {
                        x: blob_pos + hh,
                        y: edge,
                    },
                });
                sink.AddLines(&[
                    D2D_POINT_2F {
                        x: self.width,
                        y: edge,
                    },
                    D2D_POINT_2F {
                        x: self.width,
                        y: opp,
                    },
                ]);
            }
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close()?;
        }

        let surf_interop: ICompositionDrawingSurfaceInterop = self.bar_surface.cast()?;
        let mut offset = POINT::default();
        unsafe {
            let dc: ID2D1DeviceContext = surf_interop.BeginDraw(None, &mut offset)?;
            dc.SetTransform(&Matrix3x2::translation(offset.x as f32, offset.y as f32));
            dc.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            dc.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));
            let c = 165.0 / 255.0;
            let brush = dc.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: c,
                    g: c,
                    b: c,
                    a: alpha.clamp(0.0, 1.0),
                },
                None,
            )?;
            dc.FillGeometry(&geom, &brush, None);
            surf_interop.EndDraw()?;
        }
        Ok(())
    }

    pub fn show_pill(&mut self, text: &str, opacity: f32) -> Result<()> {
        if self.last_pill_text != text {
            self.draw_pill_text(text)?;
            self.last_pill_text = text.to_string();
        }
        self.pill_visual.SetOpacity(opacity.clamp(0.0, 1.0))?;
        Ok(())
    }

    pub fn set_pill_opacity(&self, opacity: f32) -> Result<()> {
        self.pill_visual.SetOpacity(opacity.clamp(0.0, 1.0))?;
        Ok(())
    }

    fn draw_pill_text(&self, text: &str) -> Result<()> {
        let font_sz = 11.0 * self.scale;
        let text_wide: Vec<u16> = text.encode_utf16().collect();
        let format: IDWriteTextFormat = unsafe {
            self.dwrite_factory.CreateTextFormat(
                w!("Segoe UI"),
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                font_sz,
                w!("en-US"),
            )?
        };
        unsafe {
            format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        }

        let layout = unsafe {
            self.dwrite_factory
                .CreateTextLayout(&text_wide, &format, self.pill_w, self.pill_h)?
        };
        if let Ok(layout1) = layout.cast::<IDWriteTextLayout1>() {
            unsafe {
                let _ = layout1.SetCharacterSpacing(
                    0.05 * font_sz,
                    0.05 * font_sz,
                    0.0,
                    DWRITE_TEXT_RANGE {
                        startPosition: 0,
                        length: text_wide.len() as u32,
                    },
                );
            }
        }
        let mut metrics = DWRITE_TEXT_METRICS::default();
        unsafe {
            layout.GetMetrics(&mut metrics)?;
        }
        let pad_x = 12.0 * self.scale;
        let pad_y = 4.0 * self.scale;
        let box_w = (metrics.widthIncludingTrailingWhitespace + pad_x * 2.0).min(self.pill_w);
        let box_h = (metrics.height + pad_y * 2.0).min(self.pill_h);
        let left = (self.pill_w - box_w) * 0.5;
        let top = self.pill_h - box_h;

        let surf_interop: ICompositionDrawingSurfaceInterop = self.pill_surface.cast()?;
        let mut offset = POINT::default();
        unsafe {
            let dc: ID2D1DeviceContext = surf_interop.BeginDraw(None, &mut offset)?;
            dc.SetTransform(&Matrix3x2::translation(offset.x as f32, offset.y as f32));
            dc.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            dc.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));

            let bg_brush = dc.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 0.40,
                },
                None,
            )?;
            let rrect = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left,
                    top,
                    right: left + box_w,
                    bottom: top + box_h,
                },
                radiusX: 20.0 * self.scale,
                radiusY: 20.0 * self.scale,
            };
            dc.FillRoundedRectangle(&rrect, &bg_brush);

            let fg_brush = dc.CreateSolidColorBrush(
                &D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 0.78,
                },
                None,
            )?;
            dc.DrawTextLayout(
                D2D_POINT_2F {
                    x: 0.0,
                    y: top + (box_h - self.pill_h) * 0.5,
                },
                &layout,
                &fg_brush,
                windows::Win32::Graphics::Direct2D::D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
            surf_interop.EndDraw()?;
        }
        Ok(())
    }

    fn fill_acrylic_grain(&self) -> Result<()> {
        const TILE: u32 = 128;
        let mut pixels = vec![0u8; (TILE * TILE * 4) as usize];
        let mut seed: u32 = 0x9E37_79B9;
        for chunk in pixels.chunks_exact_mut(4) {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let lum = (seed >> 24) as u8;
            chunk[0] = lum;
            chunk[1] = lum;
            chunk[2] = lum;
            chunk[3] = 255;
        }

        let surf_interop: ICompositionDrawingSurfaceInterop = self.grain_surface.cast()?;
        let mut offset = POINT::default();
        unsafe {
            let dc: ID2D1DeviceContext = surf_interop.BeginDraw(None, &mut offset)?;
            dc.SetTransform(&Matrix3x2::translation(offset.x as f32, offset.y as f32));
            let bmp_props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                ..Default::default()
            };
            let bmp: ID2D1Bitmap = dc
                .CreateBitmap(
                    D2D_SIZE_U {
                        width: TILE,
                        height: TILE,
                    },
                    Some(pixels.as_ptr() as *const _),
                    TILE * 4,
                    &bmp_props,
                )?
                .into();
            let brush_props = D2D1_BITMAP_BRUSH_PROPERTIES1 {
                extendModeX: D2D1_EXTEND_MODE_WRAP,
                extendModeY: D2D1_EXTEND_MODE_WRAP,
                interpolationMode: D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
            };
            let brush = dc.CreateBitmapBrush(&bmp, Some(&brush_props), None)?;
            dc.FillRectangle(
                &D2D_RECT_F {
                    left: 0.0,
                    top: 0.0,
                    right: self.width,
                    bottom: self.height,
                },
                &brush,
            );
            surf_interop.EndDraw()?;
        }
        Ok(())
    }
}

fn create_d3d11_device() -> Result<ID3D11Device> {
    for driver in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] {
        let mut dev: Option<ID3D11Device> = None;
        let res = unsafe {
            D3D11CreateDevice(
                None,
                driver,
                None,
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut dev),
                None,
                None,
            )
        };
        if res.is_ok() {
            if let Some(d) = dev {
                return Ok(d);
            }
        }
    }
    Err(Error::from(windows::Win32::Foundation::E_FAIL))
}
