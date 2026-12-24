//! Pictures that LibreOffice keeps of the charts, formulas and tables inside a presentation.
//! Only LibreOffice can read this format, so they are drawn again into an EMF file, which
//! PowerPoint and Windows know.

/// Redraws such a picture. Gives `None` for anything else.
#[cfg(not(windows))]
pub fn to_emf(_file: &[u8]) -> Option<Vec<u8>> {
    None
}

#[cfg(windows)]
pub use windows_only::to_emf;

#[cfg(windows)]
mod windows_only {
    use crate::metafile::pixel_format;
    use std::io::Cursor;
    use windows::Win32::Foundation::{COLORREF, POINT, RECT};
    use windows::Win32::Graphics::Gdi::*;
    use windows::core::PCWSTR;

    /// Files can be damaged, so nothing may take more points than this.
    const MAX_POINTS: usize = 1 << 20;

    /// Reads numbers from the start of some bytes.
    #[derive(Clone, Copy)]
    struct Data<'a>(&'a [u8]);

    impl<'a> Data<'a> {
        fn take(&mut self, count: usize) -> Option<&'a [u8]> {
            let (taken, rest) = self.0.split_at_checked(count)?;
            self.0 = rest;
            Some(taken)
        }

        fn u8(&mut self) -> Option<u8> {
            self.take(1).map(|b| b[0])
        }

        fn u16(&mut self) -> Option<u16> {
            self.take(2).map(|b| u16::from_le_bytes([b[0], b[1]]))
        }

        fn u32(&mut self) -> Option<u32> {
            self.take(4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        }

        fn i32(&mut self) -> Option<i32> {
            self.u32().map(|v| v as i32)
        }

        fn pair(&mut self) -> Option<(f64, f64)> {
            Some((self.i32()? as f64, self.i32()? as f64))
        }

        /// Parts with a version and a length, so that older programs can skip what is new.
        fn part(&mut self) -> Option<(u16, Data<'a>)> {
            let version = self.u16()?;
            let length = self.u32()? as usize;
            Some((version, Data(self.take(length)?)))
        }

        fn text(&mut self) -> Option<Vec<u16>> {
            let length = self.u16()? as usize;
            let bytes = self.take(length)?;
            Some(String::from_utf8_lossy(bytes).encode_utf16().collect())
        }

        fn wide_text(&mut self) -> Option<Vec<u16>> {
            let length = self.u16()? as usize;
            let bytes = self.take(length * 2)?;
            Some(bytes.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b)).collect())
        }

        fn points(&mut self) -> Option<Vec<(f64, f64)>> {
            let count = self.u16()? as usize;
            (0..count).map(|_| self.pair()).collect()
        }

        /// Points that can be handles of curves. The curves become short lines.
        fn curves(&mut self) -> Option<Vec<(f64, f64)>> {
            let (_, mut data) = self.part()?;
            let points = data.points()?;
            if data.u8()? == 0 {
                return Some(points);
            }
            let kinds = data.take(points.len())?;
            let is_handle = |index: usize| kinds.get(index) == Some(&2);
            let mut flat = Vec::new();
            let mut index = 0;
            while index < points.len() {
                if is_handle(index) && index > 0 && index + 1 < points.len() {
                    let (a, b, c) = (points[index - 1], points[index], points[index + 1]);
                    let d = *points.get(index + 2).unwrap_or(&points[0]);
                    for step in 1..=12 {
                        let t = step as f64 / 12.0;
                        let s = 1.0 - t;
                        let at = |a: f64, b: f64, c: f64, d: f64| {
                            s * s * s * a + 3.0 * s * s * t * b + 3.0 * s * t * t * c + t * t * t * d
                        };
                        flat.push((at(a.0, b.0, c.0, d.0), at(a.1, b.1, c.1, d.1)));
                    }
                    index += 3;
                } else {
                    flat.push(points[index]);
                    index += 1;
                }
            }
            Some(flat)
        }

        fn many(&mut self, version: u16) -> Option<Vec<Vec<(f64, f64)>>> {
            let count = self.u16()? as usize;
            let mut all: Vec<_> = (0..count).map(|_| self.points()).collect::<Option<_>>()?;
            if version >= 2 {
                for _ in 0..self.u16()? {
                    let index = self.u16()? as usize;
                    let curves = self.curves()?;
                    if let Some(points) = all.get_mut(index) {
                        *points = curves;
                    }
                }
            }
            Some(all)
        }

        fn map(&mut self) -> Option<(u16, Map)> {
            let (_, mut data) = self.part()?;
            let unit = data.u16()?;
            let origin = data.pair()?;
            let mut share = || {
                let (above, below) = data.pair()?;
                Some(if below == 0.0 { 1.0 } else { above / below })
            };
            let (x, y) = (share()?, share()?);
            // In hundredths of a millimeter.
            let size = match unit {
                0 => 1.0,
                1 => 10.0,
                2 => 100.0,
                3 => 1000.0,
                4 => 2.54,
                5 => 25.4,
                6 => 254.0,
                7 => 2540.0,
                8 => 2540.0 / 72.0,
                9 => 2540.0 / 1440.0,
                10 => 2540.0 / 96.0,
                _ => 1.0,
            };
            Some((unit, Map { origin, scale: (x * size, y * size) }))
        }

        fn picture(&mut self) -> Option<image::RgbaImage> {
            // The length is in the bytes themselves.
            let length = u32::from_le_bytes(*self.0.get(2..)?.first_chunk()?) as usize;
            if !self.0.starts_with(b"BM") {
                return None;
            }
            let bytes = self.take(length.min(self.0.len()))?;
            let reader = image::ImageReader::with_format(Cursor::new(bytes), image::ImageFormat::Bmp);
            Some(reader.decode().ok()?.into_rgba8())
        }
    }

    /// How the numbers of the file become hundredths of a millimeter.
    #[derive(Clone, Copy)]
    struct Map {
        origin: (f64, f64),
        scale: (f64, f64),
    }

    impl Map {
        fn point(&self, (x, y): (f64, f64)) -> POINT {
            POINT {
                x: whole((x + self.origin.0) * self.scale.0),
                y: whole((y + self.origin.1) * self.scale.1),
            }
        }

        fn rect(&self, a: (f64, f64), b: (f64, f64)) -> RECT {
            let (a, b) = (self.point(a), self.point(b));
            RECT { left: a.x, top: a.y, right: b.x, bottom: b.y }
        }

        fn length(&self, length: f64) -> i32 {
            whole(length * self.scale.1)
        }
    }

    /// Damaged files have numbers of any size.
    fn whole(v: f64) -> i32 {
        v.clamp(-1e8, 1e8).round() as i32
    }

    #[derive(Clone)]
    struct State {
        line: Option<COLORREF>,
        fill: Option<COLORREF>,
        ink: COLORREF,
        font: LOGFONTW,
        align: u16,
        map: Map,
    }

    /// Windows puts blue first.
    fn color(value: u32) -> COLORREF {
        let [b, g, r, _] = value.to_le_bytes();
        COLORREF(u32::from_le_bytes([r, g, b, 0]))
    }

    fn paler(color: COLORREF, lost: f64) -> COLORREF {
        let mix = |v: u8| (v as f64 + (255.0 - v as f64) * lost.clamp(0.0, 1.0)).round() as u8;
        let [r, g, b, _] = color.0.to_le_bytes();
        COLORREF(u32::from_le_bytes([mix(r), mix(g), mix(b), 0]))
    }

    pub fn to_emf(file: &[u8]) -> Option<Vec<u8>> {
        let mut data = Data(file.strip_prefix(b"VCLMTF")?);
        let (_, mut head) = data.part()?;
        head.u32()?;
        let (_, map) = head.map()?;
        let (width, height) = head.pair()?;
        let size = (map.length(width).max(1), map.length(height).max(1));
        // SAFETY: everything that is made here is given back here. Windows copies what it gets.
        unsafe {
            let area = RECT { left: 0, top: 0, right: size.0, bottom: size.1 };
            let paper = CreateEnhMetaFileW(None, PCWSTR::null(), Some(&area), PCWSTR::null());
            if paper.is_invalid() {
                return None;
            }
            let caps = |index| GetDeviceCaps(Some(paper), index).max(1) as f64;
            let across = caps(HORZRES) / caps(HORZSIZE) / 100.0;
            let down = caps(VERTRES) / caps(VERTSIZE) / 100.0;
            SetMapMode(paper, MM_ANISOTROPIC);
            let fine = 16.0;
            let _ = SetWindowExtEx(paper, 100 * fine as i32, 100 * fine as i32, None);
            let sides = (across * 100.0 * fine, down * 100.0 * fine);
            let _ = SetViewportExtEx(paper, sides.0.round() as i32, sides.1.round() as i32, None);
            SetBkMode(paper, TRANSPARENT);
            let mut painter = Painter {
                paper,
                state: State {
                    line: Some(COLORREF(0)),
                    fill: None,
                    ink: COLORREF(0),
                    font: LOGFONTW::default(),
                    align: 0,
                    map,
                },
                saved: Vec::new(),
            };
            painter.play(data);
            let drawing = CloseEnhMetaFile(paper);
            let length = GetEnhMetaFileBits(drawing, None);
            let mut bytes = vec![0; length as usize];
            GetEnhMetaFileBits(drawing, Some(&mut bytes));
            let _ = DeleteEnhMetaFile(Some(drawing));
            (length > 0).then_some(bytes)
        }
    }

    struct Painter {
        paper: HDC,
        state: State,
        saved: Vec<(u16, State)>,
    }

    impl Painter {
        fn play(&mut self, mut data: Data) {
            while let Some(kind) = data.u16() {
                let Some((version, part)) = data.part() else { return };
                // What cannot be read is left out.
                let _ = self.action(kind, version, part);
            }
        }

        fn action(&mut self, kind: u16, version: u16, mut data: Data) -> Option<()> {
            let map = self.state.map;
            match kind {
                // A line
                102 => {
                    let points = [data.pair()?, data.pair()?];
                    let width = if version >= 2 { line_width(&mut data)? } else { 0.0 };
                    self.lines(&points, width);
                }
                // Boxes and ellipses
                103..=105 => {
                    let area = map.rect(data.pair()?, data.pair()?);
                    let round = if kind == 104 { data.pair()? } else { (0.0, 0.0) };
                    let (w, h) = (map.length(round.0 * 2.0), map.length(round.1 * 2.0));
                    self.with_look(self.state.fill, 0.0, |paper| unsafe {
                        let _ = match kind {
                            105 => Ellipse(paper, area.left, area.top, area.right, area.bottom),
                            _ => RoundRect(paper, area.left, area.top, area.right, area.bottom, w, h),
                        };
                    });
                }
                109 => {
                    let mut points = data.points()?;
                    let width = if version >= 2 { line_width(&mut data)? } else { 0.0 };
                    if version >= 3 && data.u8()? != 0 {
                        points = data.curves()?;
                    }
                    self.lines(&points, width);
                }
                110 => {
                    let mut points = data.points()?;
                    if version >= 2 && data.u8()? != 0 {
                        points = data.curves()?;
                    }
                    self.areas(&[points], self.state.fill);
                }
                111 => {
                    let areas = data.many(version)?;
                    self.areas(&areas, self.state.fill);
                }
                // Text: once in an old code, and in newer files once more in Unicode.
                112 => {
                    let at = data.pair()?;
                    let mut text = data.text()?;
                    let (from, count) = (data.u16()? as usize, data.u16()? as usize);
                    if version >= 2 {
                        text = data.wide_text()?;
                    }
                    self.text(at, part_of(&text, from, count), None);
                }
                113 => {
                    let at = data.pair()?;
                    let mut text = data.text()?;
                    let (from, count) = (data.u16()? as usize, data.u16()? as usize);
                    let places = data.u32()? as usize;
                    let places: Vec<f64> = (0..places.min(MAX_POINTS))
                        .map(|_| data.i32().map(f64::from))
                        .collect::<Option<_>>()?;
                    if version >= 2 {
                        text = data.wide_text()?;
                    }
                    self.text(at, part_of(&text, from, count), Some(&places));
                }
                114 => {
                    let at = data.pair()?;
                    let mut text = data.text()?;
                    let width = data.u32()? as f64;
                    let (from, count) = (data.u16()? as usize, data.u16()? as usize);
                    if version >= 2 {
                        text = data.wide_text()?;
                    }
                    let text = part_of(&text, from, count);
                    let step = width / text.len().max(1) as f64;
                    let places: Vec<f64> = (1..=text.len()).map(|i| step * i as f64).collect();
                    self.text(at, text, Some(&places));
                }
                // Pictures, with and without see-through parts
                116..=121 => {
                    let mut picture = data.picture()?;
                    if kind >= 119 {
                        let is_marked = data.u32()? == 0x2509_1962 && data.u32()? == 0xACB2_0201;
                        if is_marked && data.u8()? == 2 {
                            let mask = data.picture()?;
                            for (pixel, mask) in picture.pixels_mut().zip(mask.pixels()) {
                                let lost = mask.0[0] as f32 / 255.0;
                                let mix = |v: u8| (v as f32 + (255.0 - v as f32) * lost) as u8;
                                pixel.0 = [mix(pixel.0[0]), mix(pixel.0[1]), mix(pixel.0[2]), 255];
                            }
                        }
                    }
                    let at = data.pair()?;
                    let own = (picture.width() as f64, picture.height() as f64);
                    let size = if matches!(kind, 116 | 119) { own } else { data.pair()? };
                    self.picture(&picture, map.rect(at, (at.0 + size.0, at.1 + size.1)));
                }
                // Only the middle of two colors, as newer files describe the rest with areas.
                125 => {
                    let area = [data.pair()?, data.pair()?];
                    let (_, mut look) = data.part()?;
                    look.u16()?;
                    let (from, to) = (color(look.u32()?), color(look.u32()?));
                    let mix = |a: u8, b: u8| ((a as u16 + b as u16) / 2) as u8;
                    let (a, b) = (from.0.to_le_bytes(), to.0.to_le_bytes());
                    let fill = COLORREF(u32::from_le_bytes([0, 1, 2, 3].map(|i| mix(a[i], b[i]))));
                    let [(l, t), (r, b)] = area;
                    let line = self.state.line.take();
                    self.areas(&[vec![(l, t), (r, t), (r, b), (l, b)]], Some(fill));
                    self.state.line = line;
                }
                // Where drawing is allowed
                128 => {
                    unsafe { SelectClipRgn(self.paper, None) };
                    if let Some(area) = region(&mut data) {
                        self.clip(area);
                    }
                }
                129 => self.clip([data.pair()?, data.pair()?]),
                130 => {
                    let area = region(&mut data)?;
                    self.clip(area);
                }
                132 | 133 => {
                    let ink = color(data.u32()?);
                    let ink = (data.u8()? != 0).then_some(ink);
                    match kind {
                        132 => self.state.line = ink,
                        _ => self.state.fill = ink,
                    }
                }
                134 => self.state.ink = color(data.u32()?),
                136 => self.state.align = data.u16()?,
                137 => {
                    let (unit, new) = data.map()?;
                    // The last kind counts from the one before.
                    self.state.map = if unit >= 13 {
                        Map {
                            origin: (map.origin.0 + new.origin.0, map.origin.1 + new.origin.1),
                            scale: (map.scale.0 * new.scale.0, map.scale.1 * new.scale.1),
                        }
                    } else {
                        new
                    };
                }
                138 => self.state.font = font(&mut data, map)?,
                139 => {
                    self.saved.push((data.u16()?, self.state.clone()));
                    unsafe { SaveDC(self.paper) };
                }
                140 => {
                    let (what, before) = self.saved.pop()?;
                    let _ = unsafe { RestoreDC(self.paper, -1) };
                    let now = std::mem::replace(&mut self.state, before);
                    // Only what was asked for comes back.
                    let is_kept = |bit: u16| what & bit == 0;
                    if is_kept(1) {
                        self.state.line = now.line;
                    }
                    if is_kept(2) {
                        self.state.fill = now.fill;
                    }
                    if is_kept(4) {
                        self.state.font = now.font;
                    }
                    if is_kept(8) {
                        self.state.ink = now.ink;
                    }
                    if is_kept(16) {
                        self.state.map = now.map;
                    }
                    if is_kept(256) {
                        self.state.align = now.align;
                    }
                }
                // See-through areas become paler.
                142 => {
                    let areas = data.many(1)?;
                    let lost = data.u16()? as f64 / 100.0;
                    let fill = self.state.fill.map(|fill| paler(fill, lost));
                    self.areas(&areas, fill);
                }
                _ => {}
            }
            Some(())
        }

        /// Draws with the line and the filling of now.
        fn with_look(&self, fill: Option<COLORREF>, width: f64, draw: impl FnOnce(HDC)) {
            // SAFETY: the pen and the brush are only thrown away once they are no longer selected.
            unsafe {
                let width = self.state.map.length(width).max(0);
                let pen = match self.state.line {
                    Some(line) => CreatePen(PS_SOLID, width, line),
                    None => CreatePen(PS_NULL, 0, COLORREF(0)),
                };
                let brush = fill.map(|fill| CreateSolidBrush(fill));
                let before_pen = SelectObject(self.paper, pen.into());
                let chosen = brush.map_or(GetStockObject(NULL_BRUSH), |brush| brush.into());
                let before_brush = SelectObject(self.paper, chosen);
                draw(self.paper);
                SelectObject(self.paper, before_pen);
                SelectObject(self.paper, before_brush);
                let _ = DeleteObject(pen.into());
                if let Some(brush) = brush {
                    let _ = DeleteObject(brush.into());
                }
            }
        }

        fn lines(&self, points: &[(f64, f64)], width: f64) {
            let points: Vec<POINT> = points.iter().map(|p| self.state.map.point(*p)).collect();
            if points.len() > 1 {
                self.with_look(None, width, |paper| {
                    let _ = unsafe { Polyline(paper, &points) };
                });
            }
        }

        fn areas(&self, areas: &[Vec<(f64, f64)>], fill: Option<COLORREF>) {
            let areas = areas.iter().filter(|area| area.len() > 1);
            let counts: Vec<i32> = areas.clone().map(|area| area.len() as i32).collect();
            let points: Vec<POINT> = areas.flatten().map(|p| self.state.map.point(*p)).collect();
            if !counts.is_empty() {
                self.with_look(fill, 0.0, |paper| {
                    let _ = unsafe { PolyPolygon(paper, points.as_ptr(), &counts) };
                });
            }
        }

        fn clip(&self, [a, b]: [(f64, f64); 2]) {
            let area = self.state.map.rect(a, b);
            unsafe { IntersectClipRect(self.paper, area.left, area.top, area.right, area.bottom) };
        }

        /// The places are those where each letter ends.
        fn text(&self, at: (f64, f64), text: &[u16], places: Option<&[f64]>) {
            let at = self.state.map.point(at);
            let ends: Vec<i32> = places
                .unwrap_or_default()
                .iter()
                .map(|end| whole(end * self.state.map.scale.0))
                .collect();
            let start = |index: usize| if index == 0 { 0 } else { ends[index - 1] };
            let steps: Vec<i32> = (0..ends.len()).map(|index| ends[index] - start(index)).collect();
            let steps = (steps.len() >= text.len() && !text.is_empty()).then_some(steps.as_ptr());
            // SAFETY: there is a step for every letter, and the font is thrown away afterwards.
            unsafe {
                let font = CreateFontIndirectW(&self.state.font);
                let before = SelectObject(self.paper, font.into());
                SetTextColor(self.paper, self.state.ink);
                let align = [TA_TOP, TA_BASELINE, TA_BOTTOM][self.state.align.min(2) as usize];
                SetTextAlign(self.paper, align);
                let text_pointer = PCWSTR(text.as_ptr());
                let count = text.len() as u32;
                let _ = ExtTextOutW(self.paper, at.x, at.y, ETO_OPTIONS(0), None, text_pointer, count, steps);
                SelectObject(self.paper, before);
                let _ = DeleteObject(font.into());
            }
        }

        fn picture(&self, picture: &image::RgbaImage, area: RECT) {
            let (width, height) = (picture.width() as i32, picture.height() as i32);
            let pixels: Vec<u8> =
                picture.pixels().flat_map(|p| [p.0[2], p.0[1], p.0[0], 0]).collect();
            let info = pixel_format(width, height);
            let (w, h) = (area.right - area.left, area.bottom - area.top);
            // SAFETY: there are as many pixels as the header says.
            unsafe {
                SetStretchBltMode(self.paper, HALFTONE);
                let bits = Some(pixels.as_ptr().cast());
                StretchDIBits(
                    self.paper, area.left, area.top, w, h, 0, 0, width, height, bits, &info,
                    DIB_RGB_COLORS, SRCCOPY,
                );
            }
        }
    }

    fn part_of(text: &[u16], from: usize, count: usize) -> &[u16] {
        let from = from.min(text.len());
        &text[from..from.saturating_add(count).min(text.len())]
    }

    fn line_width(data: &mut Data) -> Option<f64> {
        let (_, mut look) = data.part()?;
        look.u16()?;
        look.i32().map(f64::from)
    }

    /// The box around a region.
    fn region(data: &mut Data) -> Option<[(f64, f64); 2]> {
        let (_, mut data) = data.part()?;
        data.u16()?;
        if data.u16()? < 2 {
            return None;
        }
        let mut sides = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
        loop {
            match data.u16()? {
                0 => {
                    let (top, bottom) = data.pair()?;
                    (sides[1], sides[3]) = (sides[1].min(top), sides[3].max(bottom));
                }
                1 => {
                    let (left, right) = data.pair()?;
                    (sides[0], sides[2]) = (sides[0].min(left), sides[2].max(right));
                }
                _ => break,
            }
        }
        (sides[0] < sides[2]).then_some([(sides[0], sides[1]), (sides[2], sides[3])])
    }

    fn font(data: &mut Data, map: Map) -> Option<LOGFONTW> {
        let (_, mut data) = data.part()?;
        let name = data.text()?;
        data.text()?;
        let (_, height) = data.pair()?;
        let [_charset, _family, _pitch, weight, underline, strike, italic, _language, _width] = {
            let mut numbers = [0; 9];
            for number in &mut numbers {
                *number = data.u16()?;
            }
            numbers
        };
        let angle = data.u16()? as i16 as i32;
        let mut font = LOGFONTW {
            lfHeight: -map.length(height).abs(),
            lfEscapement: angle,
            lfOrientation: angle,
            // From thin (1) to black (10).
            lfWeight: if weight == 0 { 400 } else { weight as i32 * 100 - if weight > 4 { 100 } else { 0 } },
            lfItalic: (italic != 0) as u8,
            lfUnderline: (underline != 0) as u8,
            lfStrikeOut: (strike != 0) as u8,
            lfCharSet: DEFAULT_CHARSET,
            ..Default::default()
        };
        // Several names can be given.
        let first = name.split(|c| *c == b';' as u16).next().unwrap_or_default();
        for (place, letter) in font.lfFaceName.iter_mut().take(31).zip(first) {
            *place = *letter;
        }
        Some(font)
    }
}
