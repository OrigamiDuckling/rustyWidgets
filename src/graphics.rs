//! Shared Direct2D drawing. Small, infrequently updated widgets can skip the D3D device.
use crate::runtime::*;
use std::{
    cell::RefCell,
    collections::HashMap,
    path::{Path, PathBuf},
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{
            Direct2D::{Common::*, *},
            Direct3D::*,
            Direct3D11::*,
            DirectComposition::*,
            DirectWrite::*,
            Dxgi::{Common::*, *},
            Gdi::{self, AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION},
            Imaging::*,
        },
        System::Com::*,
        UI::WindowsAndMessaging::{ULW_ALPHA, UpdateLayeredWindow},
    },
    core::*,
};
use windows_numerics::{Matrix3x2, Vector2};
thread_local! {static SIZES:RefCell<HashMap<PathBuf,[f32;2]>>=RefCell::default();}
fn decode(p: &Path) -> Result<(IWICImagingFactory, IWICBitmapFrameDecode, [f32; 2])> {
    // WIC returns a retained decoder frame. Reject large bitmaps before conversion.
    unsafe {
        let f: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let frame = f
            .CreateDecoderFromFilename(
                &HSTRING::from(p.as_os_str()),
                None,
                GENERIC_READ,
                WICDecodeMetadataCacheOnLoad,
            )?
            .GetFrame(0)?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h)?;
        if w == 0 || h == 0 || u64::from(w) * u64::from(h) > 16_777_216 {
            return Err(Error::from_hresult(E_INVALIDARG));
        }
        Ok((f, frame, [w as f32, h as f32]))
    }
}
pub fn dimensions(p: &Path) -> Option<[f32; 2]> {
    SIZES.with_borrow_mut(|m| {
        if m.len() > 256 {
            m.clear()
        }
        if let Some(sz) = m.get(p) {
            return Some(*sz);
        }
        let size = decode(p).ok()?.2;
        m.insert(p.into(), size);
        Some(size)
    })
}
pub struct Graphics {
    gpu: std::cell::OnceCell<Gpu>,
    fonts: IDWriteFactory,
}
struct Gpu {
    d3: ID3D11Device,
    d2: ID2D1Device,
    dx: IDXGIFactory2,
    dc: IDCompositionDevice,
}
type ImageKey = (PathBuf, u32, u32, Option<PathBuf>, bool);
pub struct Surface {
    pub wh: (u32, u32),
    ctx: ID2D1RenderTarget,
    output: Output,
    fonts: IDWriteFactory,
    images: HashMap<ImageKey, ID2D1Bitmap>,
    formats: HashMap<(String, u32, u8, usize), IDWriteTextFormat>,
    brush: ID2D1SolidColorBrush,
}
enum Output {
    Composition {
        chain: IDXGISwapChain1,
        _target: IDCompositionTarget,
        _root: IDCompositionVisual,
    },
    Layer(Layer),
}
struct Layer {
    hwnd: HWND,
    dc: Gdi::HDC,
    bitmap: Gdi::HBITMAP,
    old: Gdi::HGDIOBJ,
    #[cfg(test)]
    bits: *mut std::ffi::c_void,
}
impl Drop for Layer {
    fn drop(&mut self) {
        // Restore the borrowed stock object before deleting our bitmap and private DC.
        unsafe {
            let _ = Gdi::SelectObject(self.dc, self.old);
            let _ = Gdi::DeleteObject(self.bitmap.into());
            let _ = Gdi::DeleteDC(self.dc);
        }
    }
}
impl Layer {
    fn new(hwnd: HWND, (w, h): (u32, u32)) -> Result<Self> {
        // The top-down BGRA buffer is owned by the DIB and remains selected for the layer lifetime.
        unsafe {
            let info = Gdi::BITMAPINFO {
                bmiHeader: Gdi::BITMAPINFOHEADER {
                    biSize: size_of::<Gdi::BITMAPINFOHEADER>() as u32,
                    biWidth: w as i32,
                    biHeight: -(h as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let bitmap =
                Gdi::CreateDIBSection(None, &info, Gdi::DIB_RGB_COLORS, &mut bits, None, 0)?;
            let dc = Gdi::CreateCompatibleDC(None);
            let old = if dc.is_invalid() {
                Gdi::HGDIOBJ::default()
            } else {
                Gdi::SelectObject(dc, bitmap.into())
            };
            if old.is_invalid() {
                let _ = Gdi::DeleteObject(bitmap.into());
                if !dc.is_invalid() {
                    let _ = Gdi::DeleteDC(dc);
                }
                return Err(Error::from_hresult(E_FAIL));
            }
            Ok(Self {
                hwnd,
                dc,
                bitmap,
                old,
                #[cfg(test)]
                bits,
            })
        }
    }
    fn present(&self, (w, h): (u32, u32)) -> Result<()> {
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        // The DC contains premultiplied pixels from the completed Direct2D frame.
        unsafe {
            UpdateLayeredWindow(
                self.hwnd,
                None,
                None,
                Some(&SIZE {
                    cx: w as i32,
                    cy: h as i32,
                }),
                Some(self.dc),
                Some(&POINT::default()),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )
        }
    }
}
impl Graphics {
    pub fn ensure(slot: &mut Option<Self>) -> Result<&Self> {
        if slot.is_none() {
            *slot = Some(Self::new()?);
        }
        Ok(slot.as_ref().unwrap())
    }
    pub fn trim(&self) {
        // Release unused device caches only when the manager leaves the screen.
        unsafe {
            let Some(gpu) = self.gpu.get() else { return };
            gpu.d2.ClearResources(0);
            if let Ok(device) = gpu.d3.cast::<IDXGIDevice3>() {
                device.Trim();
            }
        }
    }
    pub fn new() -> Result<Self> {
        Ok(Self {
            gpu: Default::default(),
            fonts: unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? },
        })
    }
    fn gpu(&self) -> Result<&Gpu> {
        if let Some(gpu) = self.gpu.get() {
            return Ok(gpu);
        }
        unsafe {
            let mut dev = None;
            for driver in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] {
                if D3D11CreateDevice(
                    None,
                    driver,
                    HMODULE::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    None,
                    D3D11_SDK_VERSION,
                    Some(&mut dev),
                    None,
                    None,
                )
                .is_ok()
                {
                    break;
                }
            }
            let d3 = dev.ok_or_else(|| Error::from_hresult(E_FAIL))?;
            let dxdev: IDXGIDevice = d3.cast()?;
            let _ = self.gpu.set(Gpu {
                d2: D2D1CreateDevice(&dxdev, None)?,
                dx: dxdev.GetAdapter()?.GetParent()?,
                dc: DCompositionCreateDevice(&dxdev)?,
                d3,
            });
            Ok(self.gpu.get().unwrap())
        }
    }
    pub fn surface(&self, h: HWND, wh: (u32, u32), layered: bool) -> Result<Surface> {
        unsafe {
            if layered {
                let layer = Layer::new(h, wh)?;
                let factory: ID2D1Factory =
                    D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
                let dc = factory.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
                    r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 96.,
                    dpiY: 96.,
                    ..Default::default()
                })?;
                dc.BindDC(
                    layer.dc,
                    &RECT {
                        left: 0,
                        top: 0,
                        right: wh.0 as i32,
                        bottom: wh.1 as i32,
                    },
                )?;
                dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
                let brush = dc.CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)?;
                return Ok(Surface {
                    wh,
                    ctx: dc.cast()?,
                    output: Output::Layer(layer),
                    fonts: self.fonts.clone(),
                    images: Default::default(),
                    formats: Default::default(),
                    brush,
                });
            }
            let gpu = self.gpu()?;
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: wh.0,
                Height: wh.1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                ..Default::default()
            };
            let chain = gpu.dx.CreateSwapChainForComposition(&gpu.d3, &desc, None)?;
            let target = gpu.dc.CreateTargetForHwnd(h, true)?;
            let root = gpu.dc.CreateVisual()?;
            root.SetContent(&chain)?;
            target.SetRoot(&root)?;
            gpu.dc.Commit()?;
            let ctx = gpu
                .d2
                .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            let surface: IDXGISurface = chain.GetBuffer(0)?;
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: desc.Format,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.,
                dpiY: 96.,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                ..Default::default()
            };
            let bitmap = ctx.CreateBitmapFromDxgiSurface(&surface, Some(&props))?;
            ctx.SetTarget(&bitmap);
            ctx.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let brush = ctx.CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)?;
            Ok(Surface {
                wh,
                ctx: ctx.cast()?,
                output: Output::Composition {
                    chain,
                    _target: target,
                    _root: root,
                },
                fonts: self.fonts.clone(),
                images: Default::default(),
                formats: Default::default(),
                brush,
            })
        }
    }
}
fn rect([x, y, w, h]: Rect) -> D2D_RECT_F {
    D2D_RECT_F {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}
fn point([x, y]: [f32; 2]) -> Vector2 {
    Vector2 { X: x, Y: y }
}
fn color(c: u32, alpha: f32) -> D2D1_COLOR_F {
    let [r, g, b, a] = c.to_be_bytes().map(|x| x as f32 / 255.);
    D2D1_COLOR_F {
        r,
        g,
        b,
        a: a * alpha,
    }
}
impl Surface {
    pub fn resize(&mut self, wh: (u32, u32)) -> Result<()> {
        let Output::Composition { chain, .. } = &self.output else {
            return Err(Error::from_hresult(E_INVALIDARG));
        };
        // Keep the visual attached across maximize/restore. DXGI requires releasing buffer references first.
        unsafe {
            let ctx: ID2D1DeviceContext = self.ctx.cast()?;
            ctx.SetTarget(None);
            chain.ResizeBuffers(0, wh.0, wh.1, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0))?;
            let buffer: IDXGISurface = chain.GetBuffer(0)?;
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.,
                dpiY: 96.,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                ..Default::default()
            };
            let target = ctx.CreateBitmapFromDxgiSurface(&buffer, Some(&props))?;
            ctx.SetTarget(&target);
            self.wh = wh;
        }
        Ok(())
    }
    pub fn discard_preview(&mut self) {
        self.images.clear();
        self.formats.clear();
    }
    pub fn start(&self) {
        unsafe {
            self.ctx.BeginDraw();
            self.ctx.Clear(Some(&D2D1_COLOR_F::default()));
        }
    }
    pub fn finish(&self) -> Result<()> {
        unsafe {
            self.ctx.EndDraw(None, None)?;
            match &self.output {
                Output::Composition { chain, .. } => chain.Present(0, DXGI_PRESENT(0)).ok(),
                Output::Layer(l) => l.present(self.wh),
            }
        }
    }
    pub fn preview(
        &mut self,
        area: Rect,
        ops: &[Draw],
        scale: f32,
        x: f32,
        y: f32,
        alpha: f32,
    ) -> Result<()> {
        self.clipped(area, |surface| surface.paint(ops, scale, x, y, alpha))
    }
    pub fn clipped(
        &mut self,
        area: Rect,
        draw: impl FnOnce(&mut Self) -> Result<()>,
    ) -> Result<()> {
        // Both the clip and its matching pop belong to the same UI-thread context.
        unsafe {
            self.ctx.SetTransform(&Matrix3x2 {
                M11: 1.,
                M22: 1.,
                ..Default::default()
            });
            self.ctx
                .PushAxisAlignedClip(&rect(area), D2D1_ANTIALIAS_MODE_ALIASED);
        }
        let res = draw(self);
        unsafe {
            self.ctx.PopAxisAlignedClip();
        }
        res
    }
    pub fn paint(&mut self, ops: &[Draw], scale: f32, x: f32, y: f32, alpha: f32) -> Result<()> {
        // The device context, brushes and bitmaps stay on this UI thread for their full lifetime.
        unsafe {
            self.ctx.SetTransform(&Matrix3x2 {
                M11: scale,
                M22: scale,
                M31: x,
                M32: y,
                ..Default::default()
            });
            let ctx = &self.ctx;
            let brush = &self.brush;
            for Draw(r, c, ink) in ops {
                let [x, y, w, h] = *r;
                if !r.iter().all(|v| v.is_finite() && v.abs() < 1e6) || w <= 0. || h <= 0. {
                    continue;
                }
                let bounds = rect(*r);
                brush.SetColor(&color(*c, alpha));
                match ink {
                    Ink::Clip => ctx.PushAxisAlignedClip(&bounds, D2D1_ANTIALIAS_MODE_ALIASED),
                    Ink::EndClip => ctx.PopAxisAlignedClip(),
                    Ink::Outline(rad, stroke) => ctx.DrawRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: bounds,
                            radiusX: *rad,
                            radiusY: *rad,
                        },
                        brush,
                        *stroke,
                        None,
                    ),
                    Ink::Box(rad) => ctx.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: bounds,
                            radiusX: *rad,
                            radiusY: *rad,
                        },
                        brush,
                    ),
                    Ink::OvalOutline(t) => ctx.DrawEllipse(
                        &D2D1_ELLIPSE {
                            point: point([x + w / 2., y + h / 2.]),
                            radiusX: w / 2.,
                            radiusY: h / 2.,
                        },
                        brush,
                        *t,
                        None,
                    ),
                    Ink::Oval => ctx.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: point([x + w / 2., y + h / 2.]),
                            radiusX: w / 2.,
                            radiusY: h / 2.,
                        },
                        brush,
                    ),
                    Ink::Line(pts, thickness) => {
                        for pair in pts.windows(2) {
                            ctx.DrawLine(point(pair[0]), point(pair[1]), brush, *thickness, None)
                        }
                    }
                    Ink::Text(s, face, size, flags, collection) => {
                        let key = (
                            face.clone(),
                            size.to_bits(),
                            *flags,
                            collection.as_ref().map_or(0, |f| f.as_raw() as usize),
                        );
                        if !self.formats.contains_key(&key) {
                            if self.formats.len() > 128 {
                                self.formats.clear()
                            }
                            let (family, weight) = font_spec(face, collection, *flags);
                            let f = self.fonts.CreateTextFormat(
                                &HSTRING::from(family),
                                collection.as_deref(),
                                weight,
                                if flags & 8 != 0 {
                                    DWRITE_FONT_STYLE_ITALIC
                                } else {
                                    DWRITE_FONT_STYLE_NORMAL
                                },
                                DWRITE_FONT_STRETCH_NORMAL,
                                *size,
                                w!("de-DE"),
                            )?;
                            f.SetWordWrapping(if flags & 64 != 0 {
                                DWRITE_WORD_WRAPPING_WRAP
                            } else {
                                DWRITE_WORD_WRAPPING_NO_WRAP
                            })?;
                            f.SetTextAlignment(match flags & 3 {
                                1 => DWRITE_TEXT_ALIGNMENT_CENTER,
                                2 => DWRITE_TEXT_ALIGNMENT_TRAILING,
                                _ => DWRITE_TEXT_ALIGNMENT_LEADING,
                            })?;
                            if flags & 32 != 0 {
                                f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                            }
                            self.formats.insert(key.clone(), f);
                        }
                        let buf = s.encode_utf16().collect::<Vec<_>>();
                        if flags & 128 != 0 && !buf.is_empty() && w > 0. && h > 0. {
                            let layout =
                                self.fonts
                                    .CreateTextLayout(&buf, &self.formats[&key], w, h)?;
                            legacy_tracking(&layout, *size, buf.len())?;
                            let inset = match flags & 3 {
                                1 => 0.,
                                2 => -size / 6.,
                                _ => size / 6.,
                            };
                            ctx.DrawTextLayout(
                                point([x + inset, y]),
                                &layout,
                                brush,
                                if flags & 16 != 0 {
                                    D2D1_DRAW_TEXT_OPTIONS_CLIP
                                } else {
                                    D2D1_DRAW_TEXT_OPTIONS_NONE
                                },
                            );
                        } else {
                            ctx.DrawText(
                                &buf,
                                &self.formats[&key],
                                &bounds,
                                brush,
                                if flags & 16 != 0 {
                                    D2D1_DRAW_TEXT_OPTIONS_CLIP
                                } else {
                                    D2D1_DRAW_TEXT_OPTIONS_NONE
                                },
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                    }
                    Ink::Picture(p, _) | Ink::PlayerImage(p, _) | Ink::Filtered(p, _) => {
                        let ([l, t, bx, by], tint, round) = match ink {
                            Ink::PlayerImage(_, radius) => {
                                ([0.; 4], c >> 8, (*radius / w.min(h)).clamp(0., 0.5))
                            }
                            Ink::Filtered(_, mask) => {
                                ([0.; 4], c >> 8, if mask.is_some() { w / h } else { 0. })
                            }
                            Ink::Picture(_, m) => (*m, 0xffffff, 0.),
                            _ => unreachable!(),
                        };
                        let mask = if let Ink::Filtered(_, mask) = ink {
                            mask.clone()
                        } else {
                            None
                        };
                        let key = (
                            p.clone(),
                            tint,
                            round.to_bits(),
                            mask.clone(),
                            matches!(ink, Ink::PlayerImage(..)),
                        );
                        if !self.images.contains_key(&key) {
                            // A new cover replaces the previous track. Keep only images still used by this player.
                            if matches!(ink, Ink::PlayerImage(..) | Ink::Filtered(..)) {
                                self.images.retain(|(file,..),_| ops.iter().any(|op| matches!(&op.2, Ink::PlayerImage(path,_) | Ink::Picture(path,_) | Ink::Filtered(path,_) if path == file)));
                            }
                            if self.images.len() >= 24 {
                                self.images.clear()
                            }
                            let (f, frame, dimensions) = decode(p)?;
                            let conv = f.CreateFormatConverter()?;
                            conv.Initialize(
                                &frame,
                                &GUID_WICPixelFormat32bppPBGRA,
                                WICBitmapDitherTypeNone,
                                None,
                                0.,
                                WICBitmapPaletteTypeCustom,
                            )?;
                            let props = D2D1_BITMAP_PROPERTIES {
                                dpiX: 96.,
                                dpiY: 96.,
                                pixelFormat: D2D1_PIXEL_FORMAT {
                                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                                },
                            };
                            let bitmap = if matches!(ink, Ink::Filtered(..)) {
                                let [sw, sh] = dimensions.map(|v| v as u32);
                                // Masked images fill the meter with a centred crop. Crop before allocation.
                                let (iw, ih) = if mask.is_some() {
                                    (
                                        ((sh as f32 * w / h).round() as u32).clamp(1, sw),
                                        ((sw as f32 * h / w).round() as u32).clamp(1, sh),
                                    )
                                } else {
                                    (sw, sh)
                                };
                                let crop = WICRect {
                                    X: ((sw - iw) / 2) as i32,
                                    Y: ((sh - ih) / 2) as i32,
                                    Width: iw as i32,
                                    Height: ih as i32,
                                };
                                let mut pixels = vec![0u8; (iw * ih * 4) as usize];
                                conv.CopyPixels(&crop, iw * 4, &mut pixels)?;
                                let mut coverage = Vec::new();
                                if let Some(path) = mask {
                                    let (_, frame, _) = decode(&path)?;
                                    let scaler = f.CreateBitmapScaler()?;
                                    scaler.Initialize(
                                        &frame,
                                        iw,
                                        ih,
                                        WICBitmapInterpolationModeLinear,
                                    )?;
                                    let mc = f.CreateFormatConverter()?;
                                    mc.Initialize(
                                        &scaler,
                                        &GUID_WICPixelFormat32bppPBGRA,
                                        WICBitmapDitherTypeNone,
                                        None,
                                        0.,
                                        WICBitmapPaletteTypeCustom,
                                    )?;
                                    coverage.resize(pixels.len(), 0u8);
                                    mc.CopyPixels(std::ptr::null(), iw * 4, &mut coverage)?;
                                }
                                let factors =
                                    [tint & 255, (tint >> 8) & 255, (tint >> 16) & 255, 255];
                                for (i, pixel) in
                                    pixels.as_chunks_mut::<4>().0.iter_mut().enumerate()
                                {
                                    let a = coverage.get(i * 4 + 3).copied().unwrap_or(255) as u32;
                                    for (channel, factor) in pixel.iter_mut().zip(factors) {
                                        *channel = ((u32::from(*channel) * a * factor + 32512)
                                            / 65025)
                                            as u8;
                                    }
                                }
                                ctx.CreateBitmap(
                                    D2D_SIZE_U {
                                        width: iw,
                                        height: ih,
                                    },
                                    Some(pixels.as_ptr().cast()),
                                    iw * 4,
                                    &props,
                                )?
                            } else if matches!(ink, Ink::PlayerImage(..)) {
                                // Decode once per artwork/tint. Center crop before applying
                                // rounded coverage to all four premultiplied components.
                                let [iw, ih] = dimensions.map(|v| v as u32);
                                let n = iw.min(ih);
                                let crop = WICRect {
                                    X: ((iw - n) / 2) as i32,
                                    Y: ((ih - n) / 2) as i32,
                                    Width: n as i32,
                                    Height: n as i32,
                                };
                                let mut pixels = vec![0u8; (n * n * 4) as usize];
                                conv.CopyPixels(&crop, n * 4, &mut pixels)?;
                                let radius = round * n as f32;
                                let factors =
                                    [tint & 255, (tint >> 8) & 255, (tint >> 16) & 255, 255];
                                for (i, pixel) in
                                    pixels.as_chunks_mut::<4>().0.iter_mut().enumerate()
                                {
                                    let dist =
                                        |v: u32| (radius - v.min(n - 1 - v) as f32 - 0.5).max(0.);
                                    let x = dist(i as u32 % n);
                                    let y = dist(i as u32 / n);
                                    let coverage = if radius == 0. || x == 0. || y == 0. {
                                        1.
                                    } else {
                                        (radius + 0.5 - x.hypot(y)).clamp(0., 1.)
                                    };
                                    for (channel, factor) in pixel.iter_mut().zip(factors) {
                                        *channel = (*channel as f32 * coverage * factor as f32
                                            / 255.)
                                            .round()
                                            as u8;
                                    }
                                }
                                ctx.CreateBitmap(
                                    D2D_SIZE_U {
                                        width: n,
                                        height: n,
                                    },
                                    Some(pixels.as_ptr().cast()),
                                    n * 4,
                                    &props,
                                )?
                            } else {
                                ctx.CreateBitmapFromWicBitmap(&conv, Some(&props))?
                            };
                            self.images.insert(key.clone(), bitmap);
                        }
                        let bitmap = &self.images[&key];
                        let sz = bitmap.GetSize();
                        let xs = [0., l, sz.width - bx, sz.width];
                        let ys = [0., t, sz.height - by, sz.height];
                        let xd = [x, x + l, x + w - bx, x + w];
                        let yd = [y, y + t, y + h - by, y + h];
                        for a in 0..3 {
                            for b in 0..3 {
                                if xd[a + 1] <= xd[a]
                                    || yd[b + 1] <= yd[b]
                                    || xs[a + 1] <= xs[a]
                                    || ys[b + 1] <= ys[b]
                                {
                                    continue;
                                }
                                let src = D2D_RECT_F {
                                    left: xs[a],
                                    top: ys[b],
                                    right: xs[a + 1],
                                    bottom: ys[b + 1],
                                };
                                let dst = D2D_RECT_F {
                                    left: xd[a],
                                    top: yd[b],
                                    right: xd[a + 1],
                                    bottom: yd[b + 1],
                                };
                                ctx.DrawBitmap(
                                    bitmap,
                                    Some(&dst),
                                    color(*c, alpha).a,
                                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                                    Some(&src),
                                )
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }
}
#[cfg(test)]
impl Surface {
    // Read only the application's own rendered target for regression testing.
    pub fn pixels(&self) -> anyhow::Result<Vec<u8>> {
        unsafe {
            self.ctx.EndDraw(None, None)?;
            let Output::Composition { chain, .. } = &self.output else {
                let Output::Layer(layer) = &self.output else {
                    unreachable!()
                };
                let _ = Gdi::GdiFlush();
                let mut buf = std::slice::from_raw_parts(
                    layer.bits.cast::<u8>(),
                    self.wh.0 as usize * self.wh.1 as usize * 4,
                )
                .to_vec();
                for px in buf.as_chunks_mut::<4>().0 {
                    px.swap(0, 2);
                }
                return Ok(buf);
            };
            let tex: ID3D11Texture2D = chain.GetBuffer(0)?;
            let dev = tex.GetDevice()?;
            let ctx = dev.GetImmediateContext()?;
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            tex.GetDesc(&mut desc);
            desc.Usage = D3D11_USAGE_STAGING;
            desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            desc.BindFlags = 0;
            desc.MiscFlags = 0;
            let mut tmp = None;
            dev.CreateTexture2D(&desc, None, Some(&mut tmp))?;
            let tmp = tmp.unwrap();
            ctx.CopyResource(&tmp, &tex);
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            ctx.Map(&tmp, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
            let mut pixels = vec![];
            for i in 0..desc.Height {
                let line = std::slice::from_raw_parts(
                    map.pData.cast::<u8>().add((i * map.RowPitch) as usize),
                    desc.Width as usize * 4,
                );
                for p in line.as_chunks::<4>().0 {
                    pixels.extend_from_slice(&[p[2], p[1], p[0], p[3]])
                }
            }
            ctx.Unmap(&tmp, 0);
            Ok(pixels)
        }
    }
    pub fn snapshot(&self, name: &str) -> anyhow::Result<()> {
        let pixels = self.pixels()?;
        let mut encoder = png::Encoder::new(std::fs::File::create(name)?, self.wh.0, self.wh.1);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.write_header()?.write_image_data(&pixels)?;
        Ok(())
    }
}
pub type Fonts = Option<std::rc::Rc<IDWriteFontCollection>>;
type FontCache =
    HashMap<Vec<(PathBuf, Option<std::time::SystemTime>)>, std::rc::Weak<IDWriteFontCollection>>;
thread_local! { static FONT_CACHE:RefCell<FontCache>=RefCell::default(); }
pub fn load_fonts(files: &[PathBuf]) -> Result<Fonts> {
    if files.is_empty() {
        return Ok(None);
    }
    // Suites share private fonts while in use. A weak entry never keeps a closed skin alive.
    let key = files
        .iter()
        .map(|p| (p.clone(), p.metadata().and_then(|v| v.modified()).ok()))
        .collect::<Vec<_>>();
    if let Some(existing) =
        FONT_CACHE.with_borrow(|cache| cache.get(&key).and_then(|weak| weak.upgrade()))
    {
        return Ok(Some(existing));
    }
    // Private DirectWrite set. Never register skin fonts globally.
    unsafe {
        let factory: IDWriteFactory5 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let builder = factory.CreateFontSetBuilder()?;
        for path in files {
            let f = factory.CreateFontFileReference(&HSTRING::from(path.as_os_str()), None)?;
            builder.AddFontFile(&f)?
        }
        let base: IDWriteFactory3 = factory.cast()?;
        builder.AddFontSet(&base.GetSystemFontSet()?)?;
        let set = std::rc::Rc::new(
            base.CreateFontCollectionFromFontSet(&builder.CreateFontSet()?)?
                .cast()?,
        );
        FONT_CACHE.with_borrow_mut(|cache| {
            cache.retain(|_, entry| entry.strong_count() > 0);
            cache.insert(key, std::rc::Rc::downgrade(&set));
        });
        Ok(Some(set))
    }
}
// Rainmeter skins often specify GDI family names such as "Metropolis Medium".
// DirectWrite combines weight variants under the typographic family. Preserve an
// exact family when it exists and use the same mapping for layout and paint.
fn font_spec<'a>(face: &'a str, fonts: &Fonts, flags: u8) -> (&'a str, DWRITE_FONT_WEIGHT) {
    let weight = match (flags & 4 != 0, flags & 32 != 0) {
        (true, true) => DWRITE_FONT_WEIGHT_SEMI_BOLD,
        (true, false) => DWRITE_FONT_WEIGHT_BOLD,
        _ => DWRITE_FONT_WEIGHT_NORMAL,
    };
    if let Some(set) = fonts {
        let has = |name: &str| {
            let mut index = 0;
            let mut exists = Default::default();
            // The collection and both output slots remain valid through this synchronous query.
            unsafe {
                set.FindFamilyName(&HSTRING::from(name), &mut index, &mut exists)
                    .is_ok()
                    && exists.as_bool()
            }
        };
        if let Some((base, suffix)) = face.rsplit_once(' ') {
            let w = match suffix.to_ascii_lowercase().as_str() {
                "medium" => DWRITE_FONT_WEIGHT_MEDIUM,
                "semibold" => DWRITE_FONT_WEIGHT_SEMI_BOLD,
                "bold" => DWRITE_FONT_WEIGHT_BOLD,
                "light" => DWRITE_FONT_WEIGHT_LIGHT,
                "thin" => DWRITE_FONT_WEIGHT_THIN,
                "black" => DWRITE_FONT_WEIGHT_BLACK,
                _ => return (face, weight),
            };
            if !has(face) && has(base) {
                return (base, if flags & 4 != 0 { weight } else { w });
            }
        }
    }
    (face, weight)
}
// GDI+ emulation used by Rainmeter for AccurateText=0. One sixth of an em
// at each edge, and one twenty-fourth of that bearing per glyph side.
fn legacy_tracking(layout: &IDWriteTextLayout, size: f32, count: usize) -> Result<()> {
    let extra = size / 144.;
    // The UTF-16 range spans the layout text. DirectWrite retains the settings.
    unsafe {
        layout.cast::<IDWriteTextLayout1>()?.SetCharacterSpacing(
            extra,
            extra,
            0.,
            DWRITE_TEXT_RANGE {
                startPosition: 0,
                length: count as u32,
            },
        )
    }
}
pub fn measure_text(
    s: &str,
    face: &str,
    size: f32,
    bold: bool,
    collection: &Fonts,
    gdi: bool,
) -> Option<[f32; 2]> {
    unsafe {
        let f: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).ok()?;
        let (family, weight) = font_spec(face, collection, if bold { 4 } else { 0 });
        let format = f
            .CreateTextFormat(
                &HSTRING::from(family),
                collection.as_deref(),
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("de-DE"),
            )
            .ok()?;
        let buf = s.encode_utf16().collect::<Vec<_>>();
        let layout = f.CreateTextLayout(&buf, &format, 16384., 16384.).ok()?;
        if gdi && !buf.is_empty() {
            legacy_tracking(&layout, size, buf.len()).ok()?;
        }
        let mut metrics = DWRITE_TEXT_METRICS::default();
        layout.GetMetrics(&mut metrics).ok()?;
        Some([
            (metrics.widthIncludingTrailingWhitespace + if gdi { size / 3. } else { 0. }).ceil(),
            metrics.height.ceil(),
        ])
    }
}
