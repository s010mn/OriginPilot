use crate::types::{AuditCoverage, AuditEnvelope, AuditIssue, AuditReport};
use roxmltree::{Document, Node};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::{Cursor, Read},
    path::PathBuf,
};
use ttf_parser::Face;

type Rect = [f64; 4];

const MAX_PIXELS: u64 = 32_000_000;
const MAX_SVG_BYTES: usize = 16 * 1024 * 1024;
const MAX_PDF_BYTES: usize = 32 * 1024 * 1024;
const MAX_AUDIT_JSON_BYTES: usize = 2950;
const MIN_LEGEND_AREA: f64 = 4000.0;
const ORIGIN_SVG_DOCTYPE: &str = r#"<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd">"#;

fn r1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

fn r2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn r4(v: f64) -> f64 {
    (v * 10000.0).round() / 10000.0
}

fn r6(v: f64) -> f64 {
    (v * 1_000_000.0).round() / 1_000_000.0
}

fn rect_intersect_area(a: Rect, b: Rect) -> f64 {
    let dx = (a[2].min(b[2]) - a[0].max(b[0])).max(0.0);
    let dy = (a[3].min(b[3]) - a[1].max(b[1])).max(0.0);
    dx * dy
}

fn rect_area(a: Rect) -> f64 {
    (a[2] - a[0]).max(0.0) * (a[3] - a[1]).max(0.0)
}

fn rect_join(a: Rect, b: Rect) -> Rect {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}

fn rect_round1(r: Rect) -> [f64; 4] {
    [r1(r[0]), r1(r[1]), r1(r[2]), r1(r[3])]
}

fn quadrant(x: f64, y: f64, w: f64, h: f64) -> String {
    let vert = if y < h * 0.5 { 'T' } else { 'B' };
    let horz = if x < w * 0.5 { 'L' } else { 'R' };
    format!("{vert}{horz}")
}

fn truncate_chars(s: &str, max_chars: usize) -> (String, bool) {
    let count = s.chars().count();
    if count <= max_chars {
        return (s.to_owned(), false);
    }
    let keep = max_chars.saturating_sub(1);
    let mut out: String = s.chars().take(keep).collect();
    out.push('…');
    (out, true)
}

fn parse_numbers(s: &str) -> Vec<f64> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let ch = bytes[i] as char;
        let is_num_char = ch.is_ascii_digit()
            || ch == '.'
            || ch == 'e'
            || ch == 'E'
            || ((ch == '+' || ch == '-')
                && (cur.is_empty() || cur.ends_with('e') || cur.ends_with('E')));
        if is_num_char {
            cur.push(ch);
            i += 1;
        } else if ch == '-' && !cur.is_empty() {
            if let Ok(v) = cur.parse::<f64>()
                && v.is_finite()
            {
                out.push(v);
            }
            cur.clear();
            cur.push(ch);
            i += 1;
        } else {
            if !cur.is_empty() {
                if let Ok(v) = cur.parse::<f64>()
                    && v.is_finite()
                {
                    out.push(v);
                }
                cur.clear();
            }
            i += 1;
        }
    }
    if !cur.is_empty()
        && let Ok(v) = cur.parse::<f64>()
        && v.is_finite()
    {
        out.push(v);
    }
    out
}

fn mat_mul(m1: [f64; 6], m2: [f64; 6]) -> [f64; 6] {
    [
        m1[0] * m2[0] + m1[2] * m2[1],
        m1[1] * m2[0] + m1[3] * m2[1],
        m1[0] * m2[2] + m1[2] * m2[3],
        m1[1] * m2[2] + m1[3] * m2[3],
        m1[0] * m2[4] + m1[2] * m2[5] + m1[4],
        m1[1] * m2[4] + m1[3] * m2[5] + m1[5],
    ]
}

fn parse_transform_attr(raw: &str) -> [f64; 6] {
    let mut acc = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
    let mut rest = raw;
    while let Some(open) = rest.find('(') {
        let name = rest[..open].trim().trim_start_matches(',').trim();
        let after = &rest[open + 1..];
        let Some(close) = after.find(')') else {
            break;
        };
        let vals = parse_numbers(&after[..close]);
        let m = match name {
            "matrix" if vals.len() == 6 => [vals[0], vals[1], vals[2], vals[3], vals[4], vals[5]],
            "translate" if !vals.is_empty() => {
                let tx = vals[0];
                let ty = vals.get(1).copied().unwrap_or(0.0);
                [1.0, 0.0, 0.0, 1.0, tx, ty]
            }
            "scale" if !vals.is_empty() => {
                let sx = vals[0];
                let sy = vals.get(1).copied().unwrap_or(sx);
                [sx, 0.0, 0.0, sy, 0.0, 0.0]
            }
            "rotate" if !vals.is_empty() => {
                let rad = vals[0].to_radians();
                let (s, c) = rad.sin_cos();
                if vals.len() >= 3 {
                    let (cx, cy) = (vals[1], vals[2]);
                    let t1 = [1.0, 0.0, 0.0, 1.0, cx, cy];
                    let r = [c, s, -s, c, 0.0, 0.0];
                    let t2 = [1.0, 0.0, 0.0, 1.0, -cx, -cy];
                    mat_mul(mat_mul(t1, r), t2)
                } else {
                    [c, s, -s, c, 0.0, 0.0]
                }
            }
            _ => [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
        };
        acc = mat_mul(acc, m);
        rest = &after[close + 1..];
    }
    acc
}

fn apply_mat(m: [f64; 6], x: f64, y: f64) -> [f64; 2] {
    [m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]]
}

pub(crate) struct PngStats {
    pub w: u32,
    pub h: u32,
    pub ink: u64,
    pub margin: Option<[u32; 4]>,
    pub blank: bool,
}

impl PngStats {
    pub fn pixels(&self) -> u64 {
        u64::from(self.w) * u64::from(self.h)
    }

    pub fn sparse(&self) -> bool {
        !self.blank && self.ink <= (self.pixels() / 10_000).max(1)
    }
}

#[inline]
fn scan_ink<const N: usize>(
    row: &[u8],
    blend: impl Fn([u8; N]) -> [u8; 3],
    mut mark: impl FnMut(u32, [u8; 3]),
) {
    let (pixels, tail) = row.as_chunks::<N>();
    debug_assert!(tail.is_empty());
    for (i, block) in pixels.chunks(16).enumerate() {
        if block == [[255; N]; 16] {
            continue;
        }
        for (j, &px) in block.iter().enumerate() {
            let rgb = blend(px);
            if rgb != [255; 3] {
                mark((i * 16 + j) as u32, rgb);
            }
        }
    }
}

pub(crate) fn inspect_png(bytes: &[u8]) -> Result<PngStats, String> {
    let mut cursor = Cursor::new(bytes);
    let mut options = png::DecodeOptions::default();
    options.set_ignore_checksums(false);
    options.set_skip_ancillary_crc_failures(false);
    let mut decoder = png::Decoder::new_with_options(&mut cursor, options);
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder
        .read_info()
        .map_err(|e| format!("PNG decode header failed: {e}"))?;
    let (w, h) = reader.info().size();
    if reader.info().animation_control.is_some() {
        return Err("expected a static PNG, got APNG".to_owned());
    }
    if w == 0 || h == 0 {
        return Err("PNG has zero dimension".to_owned());
    }
    let total_px = (w as u64)
        .checked_mul(h as u64)
        .ok_or("PNG dimension overflow")?;
    if total_px > MAX_PIXELS {
        return Err(format!(
            "PNG pixel count {total_px} exceeds budget {MAX_PIXELS}"
        ));
    }

    let color = reader.output_color_type().0;
    let bpp: usize = match color {
        png::ColorType::Grayscale => 1,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        _ => return Err(format!("unsupported expanded PNG color type {color:?}")),
    };

    let mut ink = 0u64;
    let mut first_ink = None;
    let mut varied = false;
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0u32, 0u32);

    let mut scan_row = |y: u32, row: &[u8]| {
        let mark = |x, rgb| {
            varied |= *first_ink.get_or_insert(rgb) != rgb;
            ink += 1;
            x0 = x0.min(x);
            x1 = x1.max(x + 1);
            y0 = y0.min(y);
            y1 = y1.max(y + 1);
        };
        match color {
            png::ColorType::Grayscale => scan_ink::<1>(row, |[c]| [c; 3], mark),
            png::ColorType::GrayscaleAlpha => {
                scan_ink::<2>(row, |[c, a]| [blend_white(c, a); 3], mark)
            }
            png::ColorType::Rgb => scan_ink::<3>(row, |rgb| rgb, mark),
            png::ColorType::Rgba => scan_ink::<4>(
                row,
                |[r, g, b, a]| [blend_white(r, a), blend_white(g, a), blend_white(b, a)],
                mark,
            ),
            _ => unreachable!("unsupported color type rejected above"),
        }
    };

    if reader.info().interlaced {
        let buf_len = reader
            .output_buffer_size()
            .ok_or("cannot determine interlaced PNG buffer size")?;
        let mut buf = vec![0u8; buf_len];
        let info = reader
            .next_frame(&mut buf)
            .map_err(|e| format!("PNG interlaced decode failed: {e}"))?;
        let stride = (w as usize) * bpp;
        for (y, row) in buf[..info.buffer_size()].chunks_exact(stride).enumerate() {
            scan_row(y as u32, row);
        }
    } else {
        let mut y = 0u32;
        while let Some(row) = reader
            .next_row()
            .map_err(|e| format!("PNG row decode failed: {e}"))?
        {
            scan_row(y, row.data());
            y += 1;
        }
        if y != h {
            return Err(format!("PNG row count {y} differs from height {h}"));
        }
    }
    // 读完像素后还需检查尾部块及 IEND 的 CRC。
    reader
        .finish()
        .map_err(|e| format!("PNG finish failed: {e}"))?;
    if cursor.position() != bytes.len() as u64 {
        return Err("unexpected data after PNG IEND".to_owned());
    }

    let margin = if ink == 0 {
        None
    } else {
        Some([x0, y0, w.saturating_sub(x1), h.saturating_sub(y1)])
    };

    let blank = ink == 0 || (ink == total_px && !varied);
    Ok(PngStats {
        w,
        h,
        ink,
        margin,
        blank,
    })
}

#[inline]
fn blend_white(c: u8, a: u8) -> u8 {
    let cv = c as u32;
    let av = a as u32;
    ((cv * av + 255 * (255 - av) + 127) / 255) as u8
}

#[derive(Debug, Clone)]
struct TextRun {
    raw: String,
    size: f64,
    mat: [f64; 6],
    anchor: [f64; 2],
    scope: String,
    first_font: String,
    style: usize,
    group_id: String,
}

struct SvgScene {
    view_x: f64,
    view_y: f64,
    w: f64,
    h: f64,
    runs: Vec<TextRun>,
    layers: Vec<(usize, Rect)>,
    legends: Vec<(String, Rect, usize)>,
    circles: Vec<(String, f64, f64, f64, usize)>,
    axis_lines: Vec<(String, f64, f64, f64, f64)>,
    ref_lines: Vec<(String, Rect, usize)>,
}

fn sanitize_svg_doctype(src: &str) -> Result<String, String> {
    if src.contains("<!ENTITY") {
        return Err("SVG contains forbidden <!ENTITY declaration".to_owned());
    }
    if let Some(pos) = src.find("<!DOCTYPE") {
        let tail = &src[pos..];
        let Some(end_rel) = tail.find('>') else {
            return Err("unterminated SVG DOCTYPE".to_owned());
        };
        let decl = &tail[..=end_rel];
        if decl.contains('[') {
            return Err("SVG DOCTYPE contains forbidden internal subset".to_owned());
        }
        if decl == ORIGIN_SVG_DOCTYPE {
            let mut out = String::with_capacity(src.len());
            out.push_str(&src[..pos]);
            out.push_str(&" ".repeat(decl.len()));
            out.push_str(&src[pos + decl.len()..]);
            if out.contains("<!DOCTYPE") {
                return Err("duplicate SVG DOCTYPE".to_owned());
            }
            return Ok(out);
        }
        return Err("unsupported SVG DOCTYPE declaration".to_owned());
    }
    Ok(src.to_owned())
}

fn parse_svg_scene(bytes: &[u8]) -> Result<SvgScene, String> {
    if bytes.len() > MAX_SVG_BYTES {
        return Err(format!(
            "SVG size {} exceeds budget {}",
            bytes.len(),
            MAX_SVG_BYTES
        ));
    }
    let src = std::str::from_utf8(bytes).map_err(|_| "SVG is not valid UTF-8".to_owned())?;
    let clean = sanitize_svg_doctype(src)?;
    let doc = Document::parse_with_options(
        &clean,
        roxmltree::ParsingOptions {
            allow_dtd: false,
            nodes_limit: 100_000,
        },
    )
    .map_err(|e| format!("SVG XML parse failed: {e}"))?;

    let root = doc.root_element();
    if root.tag_name().name() != "svg" {
        return Err("SVG root element is not <svg>".to_owned());
    }

    let (vx, vy, vw, vh) = if let Some(vb) = root.attribute("viewBox") {
        let nums = parse_numbers(vb);
        if nums.len() >= 4 && nums[2] > 0.0 && nums[3] > 0.0 {
            (nums[0], nums[1], nums[2], nums[3])
        } else {
            return Err("invalid SVG viewBox".to_owned());
        }
    } else {
        let w = root
            .attribute("width")
            .and_then(|s| parse_numbers(s).into_iter().next())
            .unwrap_or(1000.0);
        let h = root
            .attribute("height")
            .and_then(|s| parse_numbers(s).into_iter().next())
            .unwrap_or(1000.0);
        (0.0, 0.0, w.max(1.0), h.max(1.0))
    };

    let mut scene = SvgScene {
        view_x: vx,
        view_y: vy,
        w: vw,
        h: vh,
        runs: Vec::new(),
        layers: Vec::new(),
        legends: Vec::new(),
        circles: Vec::new(),
        axis_lines: Vec::new(),
        ref_lines: Vec::new(),
    };

    let mut order_idx = 0usize;
    walk_svg(
        root,
        [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
        0,
        &mut order_idx,
        &mut scene,
    );
    group_subscripts(&mut scene.runs);
    Ok(scene)
}

fn walk_svg(
    node: Node<'_, '_>,
    parent_mat: [f64; 6],
    depth: usize,
    order_idx: &mut usize,
    scene: &mut SvgScene,
) {
    if depth > 48 {
        return;
    }
    if !node.is_element() {
        return;
    }
    let idx = *order_idx;
    *order_idx += 1;

    let mat = match node.attribute("transform") {
        Some(t) => mat_mul(parent_mat, parse_transform_attr(t)),
        None => parent_mat,
    };

    let scope = node
        .attribute(("http://www.originlab.com/namespaces/olab", "scope"))
        .unwrap_or("");
    let tag = node.tag_name().name();

    match tag {
        "rect"
            if node
                .parent_element()
                .is_some_and(|p| p.has_tag_name("mask")) =>
        {
            if let (Some(x), Some(y), Some(w), Some(h)) = (
                attr_f64(node, "x"),
                attr_f64(node, "y"),
                attr_f64(node, "width"),
                attr_f64(node, "height"),
            ) && w > 0.0
                && h > 0.0
            {
                let layer_no = scene.layers.len() + 1;
                scene.layers.push((layer_no, [x, y, x + w, y + h]));
            }
        }
        "polygon"
            if !scope.is_empty()
                && !scope.contains('.')
                && node.attribute("fill") == Some("white") =>
        {
            if let Some(pts) = node.attribute("points") {
                let p = parse_numbers(pts);
                if p.len() == 8
                    && (p[0] - p[6]).abs() < 1e-3
                    && (p[2] - p[4]).abs() < 1e-3
                    && (p[1] - p[3]).abs() < 1e-3
                    && (p[5] - p[7]).abs() < 1e-3
                    && p[0] < p[2]
                    && p[1] < p[5]
                {
                    let area = (p[2] - p[0]) * (p[5] - p[1]);
                    if area > MIN_LEGEND_AREA {
                        scene
                            .legends
                            .push((scope.to_owned(), [p[0], p[1], p[2], p[5]], idx));
                    }
                }
            }
        }
        "circle" if scope.contains(".Plot") => {
            if let (Some(cx), Some(cy), Some(r)) = (
                attr_f64(node, "cx"),
                attr_f64(node, "cy"),
                attr_f64(node, "r"),
            ) {
                let sw = extract_style_f64(node, "stroke-width").unwrap_or(0.0);
                let pt = apply_mat(mat, cx, cy);
                scene
                    .circles
                    .push((scope.to_owned(), pt[0], pt[1], r + sw * 0.5, idx));
            }
        }
        "polyline" if scope.ends_with(".Line") => {
            if let Some(pts) = node.attribute("points") {
                let p = parse_numbers(pts);
                if p.len() >= 4 {
                    for seg in p.chunks_exact(2).collect::<Vec<_>>().windows(2) {
                        let a = apply_mat(mat, seg[0][0], seg[0][1]);
                        let b = apply_mat(mat, seg[1][0], seg[1][1]);
                        scene
                            .axis_lines
                            .push((scope.to_owned(), a[0], a[1], b[0], b[1]));
                    }
                }
            }
        }
        "polyline" | "line" if !scope.is_empty() && !scope.contains('.') => {
            let bbox = if tag == "line" {
                if let (Some(x1), Some(y1), Some(x2), Some(y2)) = (
                    attr_f64(node, "x1"),
                    attr_f64(node, "y1"),
                    attr_f64(node, "x2"),
                    attr_f64(node, "y2"),
                ) {
                    let a = apply_mat(mat, x1, y1);
                    let b = apply_mat(mat, x2, y2);
                    Some([
                        a[0].min(b[0]),
                        a[1].min(b[1]),
                        a[0].max(b[0]),
                        a[1].max(b[1]),
                    ])
                } else {
                    None
                }
            } else {
                node.attribute("points").and_then(|pts| {
                    let p = parse_numbers(pts);
                    if p.len() >= 4 {
                        let mut r = [
                            f64::INFINITY,
                            f64::INFINITY,
                            f64::NEG_INFINITY,
                            f64::NEG_INFINITY,
                        ];
                        for pair in p.chunks_exact(2) {
                            let pt = apply_mat(mat, pair[0], pair[1]);
                            r = rect_join(r, [pt[0], pt[1], pt[0], pt[1]]);
                        }
                        Some(r)
                    } else {
                        None
                    }
                })
            };
            if let Some(r) = bbox {
                scene.ref_lines.push((scope.to_owned(), r, idx));
            }
        }
        "text" => {
            let base_x = attr_f64(node, "x").unwrap_or(0.0);
            let base_y = attr_f64(node, "y").unwrap_or(0.0);
            let base_size = attr_f64(node, "font-size")
                .or_else(|| extract_style_f64(node, "font-size"))
                .unwrap_or(12.0);
            let font_family = node
                .attribute("font-family")
                .or_else(|| extract_style_str(node, "font-family"))
                .unwrap_or("Times New Roman");
            let first_font = font_family
                .split(',')
                .next()
                .unwrap_or("Times New Roman")
                .trim()
                .trim_matches(['\'', '"'])
                .to_owned();
            let style = if node.attribute("font-weight") == Some("700")
                || node.attribute("font-weight") == Some("bold")
            {
                1
            } else if node.attribute("font-style") == Some("italic") {
                2
            } else {
                0
            };

            let tspans: Vec<_> = node
                .children()
                .filter(|c| c.has_tag_name("tspan"))
                .collect();
            if tspans.is_empty() {
                if let Some(txt) = node.text()
                    && !txt.is_empty()
                {
                    push_text_run(
                        scene,
                        txt.to_owned(),
                        base_size,
                        mat,
                        [base_x, base_y],
                        scope,
                        &first_font,
                        style,
                        idx,
                    );
                }
            } else {
                for (ti, t) in tspans.iter().enumerate() {
                    let Some(txt) = t.text() else {
                        continue;
                    };
                    if txt.is_empty() {
                        continue;
                    }
                    let tx = attr_f64(*t, "x").unwrap_or(base_x);
                    let ty = attr_f64(*t, "y").unwrap_or(base_y);
                    let tsize = attr_f64(*t, "font-size")
                        .or_else(|| extract_style_f64(*t, "font-size"))
                        .unwrap_or(base_size);
                    let tfont = t
                        .attribute("font-family")
                        .map(|f| {
                            f.split(',')
                                .next()
                                .unwrap_or(&first_font)
                                .trim()
                                .trim_matches(['\'', '"'])
                                .to_owned()
                        })
                        .unwrap_or_else(|| first_font.clone());
                    push_text_run(
                        scene,
                        txt.to_owned(),
                        tsize,
                        mat,
                        [tx, ty],
                        scope,
                        &tfont,
                        style,
                        idx * 10 + ti,
                    );
                }
            }
            return;
        }
        _ => {}
    }

    for child in node.children() {
        walk_svg(child, mat, depth + 1, order_idx, scene);
    }
}

#[allow(clippy::too_many_arguments)]
fn push_text_run(
    scene: &mut SvgScene,
    raw: String,
    size: f64,
    mat: [f64; 6],
    local_xy: [f64; 2],
    scope: &str,
    first_font: &str,
    style: usize,
    uid: usize,
) {
    let anchor = apply_mat(mat, local_xy[0], local_xy[1]);
    let group_id = if scope.ends_with(".Title") {
        format_friendly_scope(scope)
    } else if let Some((k, _, _)) = scene.legends.iter().find(|(k, r, _)| {
        k == scope
            && anchor[0] >= r[0]
            && anchor[0] <= r[2]
            && anchor[1] >= r[1]
            && anchor[1] <= r[3]
    }) {
        format!(
            "{}.Legend.y{}",
            format_layer_prefix(k),
            anchor[1].round() as i64
        )
    } else if !scope.is_empty() {
        format!("{}.r{uid}", format_friendly_scope(scope))
    } else {
        format!("T{uid}")
    };

    scene.runs.push(TextRun {
        raw,
        size,
        mat,
        anchor,
        scope: scope.to_owned(),
        first_font: first_font.to_owned(),
        style,
        group_id,
    });
}

fn format_layer_prefix(scope: &str) -> String {
    if let Some(rest) = scope.strip_prefix("Layer") {
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if let Ok(n) = digits.parse::<usize>() {
            return format!("L{}", n + 1);
        }
    }
    "page".to_owned()
}

fn format_friendly_scope(scope: &str) -> String {
    let mut parts = scope.split('.');
    let first = parts.next().unwrap_or("");
    let prefix = if first.starts_with("Layer") {
        format_layer_prefix(first)
    } else if first.is_empty() {
        "page".to_owned()
    } else {
        sanitize_id(first)
    };
    let tail: Vec<String> = parts.map(sanitize_id).filter(|s| !s.is_empty()).collect();
    if tail.is_empty() {
        prefix
    } else {
        let joined = format!("{prefix}.{}", tail.join("."));
        if joined.len() <= 56 {
            joined
        } else {
            joined[..56].to_owned()
        }
    }
}

fn sanitize_id(s: &str) -> String {
    let out: String = s
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if out.is_empty() {
        "obj".to_owned()
    } else {
        out
    }
}

fn attr_f64(node: Node<'_, '_>, key: &str) -> Option<f64> {
    node.attribute(key)
        .and_then(|s| parse_numbers(s).into_iter().next())
}

fn extract_style_str<'a>(node: Node<'a, '_>, key: &str) -> Option<&'a str> {
    let style = node.attribute("style")?;
    for part in style.split(';') {
        if let Some((k, v)) = part.split_once(':')
            && k.trim().eq_ignore_ascii_case(key)
        {
            return Some(v.trim());
        }
    }
    None
}

fn extract_style_f64(node: Node<'_, '_>, key: &str) -> Option<f64> {
    extract_style_str(node, key).and_then(|v| parse_numbers(v).into_iter().next())
}

fn group_subscripts(runs: &mut [TextRun]) {
    for i in 1..runs.len().saturating_sub(1) {
        let (a, m, b) = (&runs[i - 1], &runs[i], &runs[i + 1]);
        if a.group_id.contains(".Legend.")
            && a.group_id == b.group_id
            && m.group_id.contains(".Legend.")
            && m.scope == a.scope
            && m.size <= a.size * 0.8
            && m.raw.chars().count() <= 3
            && a.anchor[0] < m.anchor[0]
            && m.anchor[0] < b.anchor[0]
            && (m.anchor[1] - a.anchor[1]).abs() <= a.size * 0.45
        {
            runs[i].group_id = a.group_id.clone();
        }
    }
}

fn is_simsun_alias(font: &str) -> bool {
    let low = font.trim().to_ascii_lowercase();
    low == "simsun" || low == "nsimsun" || low.contains("宋体") || low.starts_with("simsun")
}

fn is_numeric_label(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    let mut has_digit = false;
    for ch in trimmed.chars() {
        if ch.is_ascii_digit() || ('０'..='９').contains(&ch) {
            has_digit = true;
        } else if matches!(ch, '.' | '-' | '+' | '−' | 'e' | 'E' | '%' | ' ' | ',') {
            continue;
        } else {
            return false;
        }
    }
    has_digit
}

pub fn inspect_pdf_mediabox(bytes: &[u8]) -> Option<[f64; 4]> {
    if bytes.len() > MAX_PDF_BYTES || !bytes.starts_with(b"%PDF-") {
        return None;
    }
    let needle = b"/MediaBox";
    let pos = bytes.windows(needle.len()).position(|w| w == needle)?;
    let tail = &bytes[pos + needle.len()..bytes.len().min(pos + needle.len() + 128)];
    let open = tail.iter().position(|&b| b == b'[')?;
    let close = tail[open + 1..].iter().position(|&b| b == b']')?;
    let slice = std::str::from_utf8(&tail[open + 1..open + 1 + close]).ok()?;
    let nums = parse_numbers(slice);
    if nums.len() >= 4 {
        Some([nums[0], nums[1], nums[2], nums[3]])
    } else {
        None
    }
}

struct PdfOriginInfo {
    mediabox: Option<[f64; 4]>,
    simsun_decimal_fonts: Vec<String>,
    decimal_step_ratio: Option<f64>,
    parsed_classic: bool,
}

fn inspect_pdf_origin(bytes: &[u8]) -> PdfOriginInfo {
    let mediabox = inspect_pdf_mediabox(bytes);
    let mut info = PdfOriginInfo {
        mediabox,
        simsun_decimal_fonts: Vec::new(),
        decimal_step_ratio: None,
        parsed_classic: false,
    };
    if bytes.len() > MAX_PDF_BYTES {
        return info;
    }
    let Some(pos) = bytes
        .windows(10)
        .rposition(|s| s == b"startxref\n")
        .or_else(|| {
            bytes
                .windows(11)
                .rposition(|s| s == b"startxref\r\n")
                .map(|p| p + 1)
        })
    else {
        return info;
    };
    let after = &bytes[pos + 10..];
    let Ok(after_str) = std::str::from_utf8(after) else {
        return info;
    };
    let Some(offset) = after_str
        .lines()
        .next()
        .and_then(|l| l.trim().parse::<usize>().ok())
    else {
        return info;
    };
    if offset >= bytes.len() {
        return info;
    }
    let Ok(xref_str) = std::str::from_utf8(&bytes[offset..]) else {
        return info;
    };
    let mut lines = xref_str.lines();
    if lines.next().map(str::trim) != Some("xref") {
        return info;
    }
    let Some(n) = lines
        .next()
        .and_then(|l| l.trim().strip_prefix("0 "))
        .and_then(|v| v.parse::<usize>().ok())
    else {
        return info;
    };
    if n == 0 || n > 5000 {
        return info;
    }
    let mut offsets = Vec::with_capacity(n);
    for l in lines.take(n) {
        if l.len() < 10 {
            return info;
        }
        let Ok(o) = l[..10].parse::<usize>() else {
            return info;
        };
        offsets.push(o);
    }

    let obj_header = |i: usize| -> Option<&str> {
        let off = *offsets.get(i)?;
        if off >= bytes.len() {
            return None;
        }
        let b = &bytes[off..];
        let len = b
            .windows(7)
            .position(|sl| sl == b"\nstream" || sl == b"\nendobj" || sl == b"\rstream")?;
        std::str::from_utf8(&b[..len]).ok()
    };
    let refer = |o: &str, key: &str| -> Option<usize> {
        o.split_once(key)?
            .1
            .trim_start()
            .split_ascii_whitespace()
            .next()?
            .parse::<usize>()
            .ok()
    };

    let Some(trailer) = xref_str.split_once("trailer").map(|x| x.1) else {
        return info;
    };
    let Some(root_id) = refer(trailer, "/Root") else {
        return info;
    };
    let Some(pages_id) = obj_header(root_id).and_then(|o| refer(o, "/Pages")) else {
        return info;
    };
    let Some(page_id) = obj_header(pages_id).and_then(|o| refer(o, "/Kids [")) else {
        return info;
    };
    let Some(page_obj) = obj_header(page_id) else {
        return info;
    };
    let Some(res_id) = refer(page_obj, "/Resources") else {
        return info;
    };
    let Some(res_obj) = obj_header(res_id) else {
        return info;
    };

    let mut fonts: BTreeMap<String, (Vec<char>, String)> = BTreeMap::new();
    if let Some(font_block) = res_obj
        .split_once("/Font<<")
        .and_then(|x| x.1.split_once(">>"))
        .map(|x| x.0)
    {
        for line in font_block.lines() {
            let mut words = line.split_ascii_whitespace();
            let (Some(name), Some(id_s)) = (words.next(), words.next()) else {
                continue;
            };
            let Ok(fid) = id_s.parse::<usize>() else {
                continue;
            };
            let Some(fobj) = obj_header(fid) else {
                continue;
            };
            let mut map = Vec::new();
            if fobj.contains("/Subtype /Type3")
                && let Some(enc_obj) = refer(fobj, "/Encoding").and_then(obj_header)
                && let Some(diff_block) = enc_obj
                    .split_once("/Differences[1")
                    .and_then(|x| x.1.split_once(']'))
                    .map(|x| x.0)
            {
                map.push('\0');
                for tok in diff_block.split_ascii_whitespace() {
                    if let Some(cp) = tok.strip_prefix("/s").and_then(|v| v.parse::<u32>().ok()) {
                        map.push(char::from_u32(cp).unwrap_or('\u{fffd}'));
                    }
                }
            }
            let fname = fobj
                .lines()
                .find_map(|l| {
                    l.trim()
                        .strip_prefix("/BaseFont /")
                        .or_else(|| l.trim().strip_prefix("/Name /"))
                })
                .unwrap_or("Unknown")
                .to_owned();
            fonts.insert(name.to_owned(), (map, fname));
        }
    }

    let Some(stream_id) = refer(page_obj, "/Contents") else {
        return info;
    };
    let Some(stream_off) = offsets.get(stream_id).copied() else {
        return info;
    };
    let Some(head) = obj_header(stream_id) else {
        return info;
    };
    if !head.contains("/FlateDecode") {
        return info;
    }
    let Some(len_id) = refer(head, "/Length") else {
        return info;
    };
    let len_val = obj_header(len_id)
        .and_then(|s| s.lines().last())
        .and_then(|l| l.trim().parse::<usize>().ok());
    let Some(stream_len) = len_val else {
        return info;
    };
    let raw = &bytes[stream_off..];
    let Some(start) = raw
        .windows(8)
        .position(|x| x == b"\nstream\n")
        .map(|p| p + 8)
    else {
        return info;
    };
    if start + stream_len > raw.len() {
        return info;
    }

    let mut data = String::new();
    if flate2::read::ZlibDecoder::new(&raw[start..start + stream_len])
        .take(2_000_001)
        .read_to_string(&mut data)
        .is_err()
    {
        return info;
    }

    info.parsed_classic = true;
    let mut cur: Option<(String, String, Vec<i32>)> = None;
    for l in data.lines() {
        if l == "BT" {
            cur = Some((String::new(), String::new(), Vec::new()));
            continue;
        }
        if l == "ET" {
            if let Some((txt, fname, steps)) = cur.take()
                && txt.contains('.')
                && is_numeric_label(&txt)
            {
                if let Some((_, base_font)) = fonts.get(&fname)
                    && is_simsun_alias(base_font)
                    && !info.simsun_decimal_fonts.contains(base_font)
                {
                    info.simsun_decimal_fonts.push(base_font.clone());
                }
                let chars: Vec<char> = txt.chars().collect();
                if let Some(dot_idx) = chars.iter().position(|&c| c == '.')
                    && dot_idx < steps.len()
                    && steps.len() >= 2
                {
                    let dot_step = steps[dot_idx].abs() as f64;
                    let mut digit_steps: Vec<f64> = steps
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| *i != dot_idx)
                        .map(|(_, s)| s.abs() as f64)
                        .filter(|&v| v > 0.0)
                        .collect();
                    if !digit_steps.is_empty() {
                        digit_steps.sort_by(f64::total_cmp);
                        let med = digit_steps[digit_steps.len() / 2];
                        if med > 0.0 {
                            let ratio = dot_step / med;
                            info.decimal_step_ratio = Some(
                                info.decimal_step_ratio
                                    .map_or(ratio, |prev| prev.max(ratio)),
                            );
                        }
                    }
                }
            }
            continue;
        }
        if let Some((s, f, steps)) = &mut cur {
            if l.ends_with(" Tf") {
                if let Some(font_tok) = l.split_ascii_whitespace().next() {
                    *f = font_tok.to_owned();
                }
            } else if l.ends_with(" Tj")
                && let Some((prefix, rest)) = l.split_once('(')
                && let Some(tok) = rest.strip_suffix(") Tj")
            {
                if !prefix.trim().is_empty()
                    && let Some(dx) = prefix
                        .split_ascii_whitespace()
                        .next()
                        .and_then(|v| v.parse::<i32>().ok())
                {
                    steps.push(dx);
                }
                let code_opt = match tok.as_bytes() {
                    [x] => Some(*x),
                    [b'\\', x @ (b'(' | b')' | b'\\')] => Some(*x),
                    _ => tok
                        .strip_prefix('\\')
                        .and_then(|o| u8::from_str_radix(o, 8).ok()),
                };
                if let Some(code) = code_opt
                    && let Some((map, _)) = fonts.get(f.as_str())
                {
                    let ch = if map.is_empty() {
                        code as char
                    } else {
                        map.get(code as usize).copied().unwrap_or('\u{fffd}')
                    };
                    s.push(ch);
                }
            }
        }
    }
    info
}

struct FontBank {
    _storage: Vec<Vec<u8>>,
    face_specs: Vec<(usize, u32)>,
}

impl FontBank {
    fn load_windows_fonts() -> Self {
        let specs = [
            ("times.ttf", 0u32),
            ("timesbd.ttf", 0u32),
            ("timesi.ttf", 0u32),
            ("msgothic.ttc", 2u32),
            ("simsun.ttc", 0u32),
        ];
        let mut storage = Vec::new();
        let mut face_specs = Vec::new();
        for (name, face_idx) in specs {
            let p =
                PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| "C:/Windows".into()))
                    .join("Fonts")
                    .join(name);
            if let Ok(bytes) = fs::read(&p)
                && Face::parse(&bytes, face_idx).is_ok()
            {
                let slot = storage.len();
                storage.push(bytes);
                face_specs.push((slot, face_idx));
            }
        }
        Self {
            _storage: storage,
            face_specs,
        }
    }

    fn faces(&self) -> Vec<Face<'_>> {
        self.face_specs
            .iter()
            .filter_map(|&(slot, idx)| Face::parse(&self._storage[slot], idx).ok())
            .collect()
    }
}

pub fn run_audit(
    png_bytes: &[u8],
    svg_bytes: Option<&[u8]>,
    pdf_bytes: Option<&[u8]>,
    policy: &str,
    width_mm: f64,
    expect_layers: Option<usize>,
    native_3d_layers: Option<usize>,
) -> Result<AuditEnvelope, String> {
    let mut hasher = Sha256::new();
    hasher.update(png_bytes);
    if let Some(s) = svg_bytes {
        hasher.update(s);
    }
    if let Some(p) = pdf_bytes {
        hasher.update(p);
    }
    let digest = hasher.finalize();
    let audit_id: String = digest[..8].iter().map(|b| format!("{b:02x}")).collect();

    if !width_mm.is_finite() || width_mm <= 0.0 || expect_layers == Some(0) {
        return Err("Expected a positive width and layer count".into());
    }
    if expect_layers.is_some() && svg_bytes.is_none() {
        return Err("--expect-layers requires an SVG".into());
    }
    if let Some(pdf) = pdf_bytes
        && (!pdf.starts_with(b"%PDF-") || inspect_pdf_mediabox(pdf).is_none())
    {
        return Err("Expected a PDF with a readable MediaBox".into());
    }
    let png_stats = inspect_png(png_bytes)?;
    let pw = png_stats.w as f64;
    let ph = png_stats.h as f64;
    let total_px = (png_stats.w as f64) * (png_stats.h as f64);
    let ratio = png_stats.ink as f64 / total_px;

    let mut src_list = vec!["png".to_owned()];
    let mut issues: Vec<AuditIssue> = Vec::new();
    let mut cov = AuditCoverage {
        canvas: "measured".to_owned(),
        layers: "unknown".to_owned(),
        text: "unknown".to_owned(),
        font: "unknown".to_owned(),
        words: "disabled".to_owned(),
        legend: "unknown".to_owned(),
    };

    if png_stats.sparse() {
        issues.push(make_issue(
            "SPARSE_INK",
            "review",
            "png",
            "measured",
            "page",
        ));
    }
    if png_stats.blank {
        issues.push(make_issue("BLANK", "fail", "png", "measured", "page"));
    } else if let Some(m) = png_stats.margin
        && m.contains(&0)
    {
        let mut iss = make_issue("EDGE_TOUCH", "review", "png", "measured", "page");
        iss.over_px = Some([
            if m[0] == 0 { 1.0 } else { 0.0 },
            if m[1] == 0 { 1.0 } else { 0.0 },
            if m[2] == 0 { 1.0 } else { 0.0 },
            if m[3] == 0 { 1.0 } else { 0.0 },
        ]);
        issues.push(iss);
    }

    let mut frames_out: Option<Vec<[f64; 5]>> = None;
    let mut text_triple: Option<[usize; 3]> = None;
    let mut tick_triple: Option<[usize; 3]> = None;
    let mut pt_triple: Option<[f64; 3]> = None;

    if let Some(sb) = svg_bytes {
        src_list.push("svg".to_owned());
        match parse_svg_scene(sb) {
            Ok(scene) => {
                let sx = pw / scene.w;
                let sy = ph / scene.h;
                let map_pt = |x: f64, y: f64| -> [f64; 2] {
                    [(x - scene.view_x) * sx, (y - scene.view_y) * sy]
                };
                let map_rect = |r: Rect| -> Rect {
                    let a = map_pt(r[0], r[1]);
                    let b = map_pt(r[2], r[3]);
                    [
                        a[0].min(b[0]),
                        a[1].min(b[1]),
                        a[0].max(b[0]),
                        a[1].max(b[1]),
                    ]
                };

                if !scene.layers.is_empty() {
                    cov.layers = "measured".to_owned();
                    let mapped_layers: Vec<(usize, Rect)> = scene
                        .layers
                        .iter()
                        .map(|(n, r)| (*n, map_rect(*r)))
                        .collect();
                    frames_out = Some(
                        mapped_layers
                            .iter()
                            .map(|(n, r)| [*n as f64, r1(r[0]), r1(r[1]), r1(r[2]), r1(r[3])])
                            .collect(),
                    );
                    if let Some(exp) = expect_layers
                        && mapped_layers.len() != exp
                    {
                        let mut iss =
                            make_issue("LAYER_COUNT_MISMATCH", "fail", "svg", "measured", "page");
                        iss.reason = Some(format!("got_{}_expect_{exp}", mapped_layers.len()));
                        issues.push(iss);
                    }
                    for i in 0..mapped_layers.len() {
                        let (na, ra) = mapped_layers[i];
                        if ra[2] <= 0.0 || ra[3] <= 0.0 || ra[0] >= pw || ra[1] >= ph {
                            let mut iss = make_issue(
                                "LAYER_OFF_PAGE",
                                "fail",
                                "svg",
                                "measured",
                                &format!("L{na}"),
                            );
                            iss.box_a = Some(rect_round1(ra));
                            issues.push(iss);
                        }
                        for &(nb, rb) in &mapped_layers[i + 1..] {
                            let inter = rect_intersect_area(ra, rb);
                            if inter > 1.0 {
                                let aa = rect_area(ra);
                                let ab = rect_area(rb);
                                let union = (aa + ab - inter).max(1.0);
                                let iou = inter / union;
                                let cover = inter / aa.min(ab).max(1.0);
                                let cx = (ra[0].max(rb[0]) + ra[2].min(rb[2])) * 0.5;
                                let cy = (ra[1].max(rb[1]) + ra[3].min(rb[3])) * 0.5;
                                let level = if cover > 0.85 { "fail" } else { "review" };
                                let mut iss = make_issue(
                                    "LAYER_OVERLAP",
                                    level,
                                    "svg",
                                    "measured",
                                    &format!("L{na}"),
                                );
                                iss.b = Some(format!("L{nb}"));
                                iss.box_a = Some(rect_round1(ra));
                                iss.box_b = Some(rect_round1(rb));
                                iss.at = Some([r1(cx), r1(cy)]);
                                iss.q = Some(quadrant(cx, cy, pw, ph));
                                iss.iou = Some(r4(iou));
                                iss.cover = Some(r4(cover));
                                iss.overlap_px2 = Some(r1(inter));
                                issues.push(iss);
                            }
                        }
                    }
                } else if let Some(n) = native_3d_layers
                    && svg_bytes.is_some_and(|svg| svg.windows(6).any(|s| s == b"<image"))
                {
                    // OpenGL 三维图以位图嵌入 SVG, 不含二维轴框。图层数来自重开的工程。
                    cov.layers = "opju".to_owned();
                    if let Some(exp) = expect_layers
                        && exp != n
                    {
                        let mut issue =
                            make_issue("LAYER_COUNT_MISMATCH", "fail", "opju", "measured", "page");
                        issue.reason = Some(format!("got_{n}_expect_{exp}"));
                        issues.push(issue);
                    }
                    issues.push(make_issue("RASTER_3D", "review", "svg", "measured", "page"));
                } else if let Some(exp) = expect_layers
                    && exp > 0
                {
                    let mut iss =
                        make_issue("LAYER_COUNT_MISMATCH", "fail", "svg", "measured", "page");
                    iss.reason = Some(format!("got_0_expect_{exp}"));
                    issues.push(iss);
                }

                if !scene.runs.is_empty() {
                    let bank = FontBank::load_windows_fonts();
                    let faces = bank.faces();
                    let has_fonts = faces.len() >= 3;
                    cov.text = if has_fonts {
                        "estimated".to_owned()
                    } else {
                        "partial".to_owned()
                    };
                    cov.font = "partial".to_owned();
                    cov.words = "disabled".to_owned();

                    let mut boxes: BTreeMap<String, Rect> = BTreeMap::new();
                    let mut group_texts: BTreeMap<String, String> = BTreeMap::new();
                    let mut sizes_pt: Vec<f64> = Vec::new();
                    let mut total_chars = 0usize;
                    let mut native_ticks = 0usize;
                    let mut manual_nums = 0usize;
                    let mut simsun_ticks = 0usize;

                    for run in &scene.runs {
                        total_chars += run.raw.chars().count();
                        group_texts
                            .entry(run.group_id.clone())
                            .or_default()
                            .push_str(&run.raw);

                        let is_cn_first = is_simsun_alias(&run.first_font);
                        if run.scope.contains("TickLabel") {
                            native_ticks += 1;
                            if is_cn_first {
                                simsun_ticks += 1;
                                let mut iss = make_issue(
                                    "SIMSUN_REQUESTED",
                                    "review",
                                    "svg",
                                    "measured",
                                    &run.group_id,
                                );
                                let (ex, sh) = truncate_chars(run.raw.trim(), 24);
                                iss.text_a = Some(ex);
                                if sh {
                                    iss.short = Some(true);
                                }
                                iss.font = Some(run.first_font.clone());
                                let p = map_pt(run.anchor[0], run.anchor[1]);
                                iss.at = Some([r1(p[0]), r1(p[1])]);
                                iss.q = Some(quadrant(p[0], p[1], pw, ph));
                                issues.push(iss);
                            }
                        } else if !run.scope.contains('.') && is_numeric_label(&run.raw) {
                            manual_nums += 1;
                            if is_cn_first && run.raw.contains('.') {
                                let mut iss = make_issue(
                                    "SIMSUN_REQUESTED",
                                    "review",
                                    "svg",
                                    "measured",
                                    &run.group_id,
                                );
                                let (ex, sh) = truncate_chars(run.raw.trim(), 24);
                                iss.text_a = Some(ex);
                                if sh {
                                    iss.short = Some(true);
                                }
                                iss.font = Some(run.first_font.clone());
                                issues.push(iss);
                            }
                        }

                        let [ax, ay, bx, by, _, _] = run.mat;
                        let em_scale_y = bx.hypot(by);
                        let print_pt = run.size * em_scale_y * (width_mm * 72.0 / 25.4) / scene.w;
                        for ch in run.raw.chars() {
                            if !ch.is_whitespace() && print_pt.is_finite() && print_pt > 0.0 {
                                sizes_pt.push(print_pt);
                            }
                        }

                        if has_fonts {
                            let [x0, y0] = run.anchor;
                            let mut pen = 0.0;
                            let primary = run.style.min(faces.len().saturating_sub(1));
                            let mut order: Vec<usize> = Vec::with_capacity(faces.len());
                            if is_cn_first && faces.len() >= 5 {
                                order.push(4);
                                order.push(3);
                                order.push(primary);
                            } else {
                                order.push(primary);
                                if faces.len() >= 4 {
                                    order.push(3);
                                }
                                if faces.len() >= 5 {
                                    order.push(4);
                                }
                            }
                            for idx in 0..faces.len() {
                                if !order.contains(&idx) {
                                    order.push(idx);
                                }
                            }

                            for ch in run.raw.chars() {
                                let Some((fi, gid)) = order
                                    .iter()
                                    .copied()
                                    .find_map(|j| faces[j].glyph_index(ch).map(|g| (j, g)))
                                else {
                                    pen += run.size * 0.55;
                                    continue;
                                };
                                let face = &faces[fi];
                                let upem = face.units_per_em().max(1) as f64;
                                let em = run.size / upem;
                                if let Some(bb) = face.glyph_bounding_box(gid) {
                                    let mut r = [
                                        f64::INFINITY,
                                        f64::INFINITY,
                                        f64::NEG_INFINITY,
                                        f64::NEG_INFINITY,
                                    ];
                                    for u in [bb.x_min, bb.x_max] {
                                        for v in [bb.y_min, bb.y_max] {
                                            let lx = pen + em * (u as f64);
                                            let ly = -em * (v as f64);
                                            let gx = x0 + ax * lx + bx * ly;
                                            let gy = y0 + ay * lx + by * ly;
                                            let p = map_pt(gx, gy);
                                            r = rect_join(r, [p[0], p[1], p[0], p[1]]);
                                        }
                                    }
                                    boxes
                                        .entry(run.group_id.clone())
                                        .and_modify(|prev| *prev = rect_join(*prev, r))
                                        .or_insert(r);
                                }
                                let adv = face.glyph_hor_advance(gid).unwrap_or(0) as f64 * em;
                                pen += adv;
                            }
                        }
                    }

                    text_triple = Some([scene.runs.len(), total_chars, group_texts.len()]);
                    tick_triple = Some([native_ticks, manual_nums, simsun_ticks]);

                    if !sizes_pt.is_empty() {
                        sizes_pt.sort_by(f64::total_cmp);
                        let min_pt = sizes_pt[0];
                        let max_pt = *sizes_pt.last().unwrap_or(&min_pt);
                        let mid = sizes_pt.len() / 2;
                        let med_pt = if sizes_pt.len() % 2 == 1 {
                            sizes_pt[mid]
                        } else {
                            (sizes_pt[mid - 1] + sizes_pt[mid]) * 0.5
                        };
                        pt_triple = Some([r2(min_pt), r2(med_pt), r2(max_pt)]);
                    }

                    let box_vec: Vec<(String, Rect)> = boxes.into_iter().collect();
                    for (i, (ka, ra)) in box_vec.iter().enumerate() {
                        let over = [
                            (-ra[0]).max(0.0),
                            (-ra[1]).max(0.0),
                            (ra[2] - pw).max(0.0),
                            (ra[3] - ph).max(0.0),
                        ];
                        if over.iter().any(|&v| v > 1.0) {
                            let mut iss = make_issue("TEXT_OOB", "review", "svg", "estimated", ka);
                            if let Some(txt) = group_texts.get(ka) {
                                let (ex, sh) = truncate_chars(txt.trim(), 28);
                                iss.text_a = Some(ex);
                                if sh {
                                    iss.short = Some(true);
                                }
                            }
                            iss.box_a = Some(rect_round1(*ra));
                            iss.over_px =
                                Some([r1(over[0]), r1(over[1]), r1(over[2]), r1(over[3])]);
                            issues.push(iss);
                        }
                        for (kb, rb) in &box_vec[i + 1..] {
                            let inter = rect_intersect_area(*ra, *rb);
                            if inter > 4.0 {
                                let aa = rect_area(*ra);
                                let ab = rect_area(*rb);
                                let iou = inter / (aa + ab - inter).max(1.0);
                                let cx = (ra[0].max(rb[0]) + ra[2].min(rb[2])) * 0.5;
                                let cy = (ra[1].max(rb[1]) + ra[3].min(rb[3])) * 0.5;
                                let mut iss =
                                    make_issue("BOX_HIT", "review", "svg", "estimated", ka);
                                iss.b = Some(kb.clone());
                                if let Some(ta) = group_texts.get(ka) {
                                    let (ex, sh) = truncate_chars(ta.trim(), 24);
                                    iss.text_a = Some(ex);
                                    if sh {
                                        iss.short = Some(true);
                                    }
                                }
                                if let Some(tb) = group_texts.get(kb) {
                                    let (ex, sh) = truncate_chars(tb.trim(), 24);
                                    iss.text_b = Some(ex);
                                    if sh {
                                        iss.short = Some(true);
                                    }
                                }
                                iss.box_a = Some(rect_round1(*ra));
                                iss.box_b = Some(rect_round1(*rb));
                                iss.at = Some([r1(cx), r1(cy)]);
                                iss.q = Some(quadrant(cx, cy, pw, ph));
                                iss.iou = Some(r4(iou));
                                iss.overlap_px2 = Some(r1(inter));
                                issues.push(iss);
                            }
                        }
                    }
                }

                if !scene.legends.is_empty() {
                    cov.legend = "estimated".to_owned();
                    for (ls, lbox_svg, l_order) in &scene.legends {
                        let lbox_px = map_rect(*lbox_svg);
                        let lid = format!("{}.Legend", format_layer_prefix(ls));

                        for (ps, cx, cy, r, p_order) in &scene.circles {
                            if p_order < l_order && ps.split('.').next() == Some(ls.as_str()) {
                                let nearest_x = cx.clamp(lbox_svg[0], lbox_svg[2]);
                                let nearest_y = cy.clamp(lbox_svg[1], lbox_svg[3]);
                                let dist = (cx - nearest_x).hypot(cy - nearest_y);
                                if dist < *r {
                                    let depth_px = (*r - dist) * sx.min(sy);
                                    let p = map_pt(nearest_x, nearest_y);
                                    let mut iss = make_issue(
                                        "LEGEND_PLOT",
                                        "review",
                                        "svg",
                                        "estimated",
                                        &lid,
                                    );
                                    iss.b = Some(format_friendly_scope(ps));
                                    iss.box_a = Some(rect_round1(lbox_px));
                                    iss.at = Some([r1(p[0]), r1(p[1])]);
                                    iss.q = Some(quadrant(p[0], p[1], pw, ph));
                                    iss.depth_px = Some(r1(depth_px));
                                    issues.push(iss);
                                    break;
                                }
                            }
                        }

                        for (ascope, x1, y1, x2, y2) in &scene.axis_lines {
                            if ascope.split('.').next() == Some(ls.as_str()) {
                                let line_box = [x1.min(*x2), y1.min(*y2), x1.max(*x2), y1.max(*y2)];
                                let inter_x =
                                    lbox_svg[2].min(line_box[2]) - lbox_svg[0].max(line_box[0]);
                                let inter_y =
                                    lbox_svg[3].min(line_box[3]) - lbox_svg[1].max(line_box[1]);
                                if inter_x > 1.0 && inter_y >= -0.5
                                    || inter_y > 1.0 && inter_x >= -0.5
                                {
                                    let mx = (lbox_svg[0].max(line_box[0])
                                        + lbox_svg[2].min(line_box[2]))
                                        * 0.5;
                                    let my = (lbox_svg[1].max(line_box[1])
                                        + lbox_svg[3].min(line_box[3]))
                                        * 0.5;
                                    let p = map_pt(mx, my);
                                    let mut iss = make_issue(
                                        "LEGEND_AXIS",
                                        "review",
                                        "svg",
                                        "estimated",
                                        &lid,
                                    );
                                    iss.b = Some(format_friendly_scope(ascope));
                                    iss.box_a = Some(rect_round1(lbox_px));
                                    iss.at = Some([r1(p[0]), r1(p[1])]);
                                    iss.q = Some(quadrant(p[0], p[1], pw, ph));
                                    issues.push(iss);
                                    break;
                                }
                            }
                        }

                        for (r_idx, (rscope, rbox, r_order)) in scene.ref_lines.iter().enumerate() {
                            if r_order > l_order && rscope == ls {
                                let inter_x = lbox_svg[2].min(rbox[2]) - lbox_svg[0].max(rbox[0]);
                                let inter_y = lbox_svg[3].min(rbox[3]) - lbox_svg[1].max(rbox[1]);
                                if inter_x >= -0.5
                                    && inter_y >= -0.5
                                    && (inter_x > 1.0 || inter_y > 1.0)
                                {
                                    let mx =
                                        (lbox_svg[0].max(rbox[0]) + lbox_svg[2].min(rbox[2])) * 0.5;
                                    let my =
                                        (lbox_svg[1].max(rbox[1]) + lbox_svg[3].min(rbox[3])) * 0.5;
                                    let p = map_pt(mx, my);
                                    let mut iss = make_issue(
                                        "LINE_OVER_LEGEND",
                                        "review",
                                        "svg",
                                        "estimated",
                                        &lid,
                                    );
                                    iss.b = Some(format!(
                                        "{}.Line{}",
                                        format_layer_prefix(ls),
                                        r_idx + 1
                                    ));
                                    iss.at = Some([r1(p[0]), r1(p[1])]);
                                    iss.q = Some(quadrant(p[0], p[1], pw, ph));
                                    issues.push(iss);
                                    break;
                                }
                            }
                        }
                    }
                }
            }
            Err(err) => {
                let mut iss = make_issue("SVG_PARSE_ERROR", "incomplete", "svg", "unknown", "page");
                iss.reason = Some(sanitize_id(&err));
                issues.push(iss);
            }
        }
    }

    if let Some(pb) = pdf_bytes {
        src_list.push("pdf".to_owned());
        let pinfo = inspect_pdf_origin(pb);
        if let Some(mb) = pinfo.mediabox {
            let bw = (mb[2] - mb[0]).abs();
            let bh = (mb[3] - mb[1]).abs();
            if bw <= 10.0 || bh <= 10.0 {
                let mut iss = make_issue("PDF_TINY_PAGE", "fail", "pdf", "measured", "page");
                iss.box_a = Some([r1(mb[0]), r1(mb[1]), r1(mb[2]), r1(mb[3])]);
                issues.push(iss);
            }
        }
        if pinfo.parsed_classic {
            if !pinfo.simsun_decimal_fonts.is_empty() {
                cov.font = "measured".to_owned();
                let mut iss = make_issue("SIMSUN_RESOURCE", "review", "pdf", "measured", "page");
                iss.font = Some(pinfo.simsun_decimal_fonts[0].clone());
                iss.step_ratio = pinfo.decimal_step_ratio.map(r4);
                issues.push(iss);
            } else if let Some(sr) = pinfo.decimal_step_ratio
                && sr > 0.85
            {
                let mut iss = make_issue("DECIMAL_GAP", "review", "pdf", "measured", "page");
                iss.step_ratio = Some(r4(sr));
                issues.push(iss);
            }
        }
    }

    if cov.legend == "unknown" {
        issues.push(make_issue(
            "LEGEND_UNCHECKED",
            "review",
            "svg",
            "unknown",
            "page",
        ));
    }
    issues.sort_by(|a, b| {
        level_rank(&a.level)
            .cmp(&level_rank(&b.level))
            .then_with(|| a.code.cmp(&b.code))
            .then_with(|| a.a.cmp(&b.a))
    });

    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for iss in &issues {
        *counts.entry(iss.code.clone()).or_insert(0) += 1;
    }

    let status = if issues.iter().any(|i| i.level == "fail") {
        "fail"
    } else if issues.iter().any(|i| i.level == "incomplete") {
        "incomplete"
    } else if !issues.is_empty() || cov.layers == "unknown" || cov.text == "unknown" {
        "review"
    } else {
        "pass"
    };

    let total_n = issues.len();
    let mut env = AuditEnvelope {
        v: 1,
        status: status.to_owned(),
        report: AuditReport {
            policy: policy.to_owned(),
            id: Some(audit_id),
            src: src_list,
            width_mm: r2(width_mm),
            px: [png_stats.w, png_stats.h],
            aspect: Some(r6(pw / ph)),
            ink: png_stats.ink,
            ratio: Some(r6(ratio)),
            margin: png_stats.margin,
            frames: frames_out,
            text: text_triple,
            tick: tick_triple,
            pt: pt_triple,
            ban: None,
            cov,
            counts: if counts.is_empty() {
                None
            } else {
                Some(counts)
            },
            complete: Some(true),
            n: total_n,
            offset: None,
            more: 0,
            issues: Vec::new(),
        },
    };

    for iss in issues {
        env.report.issues.push(iss);
        env.report.more = total_n.saturating_sub(env.report.issues.len());
        let bytes_len = serde_json::to_vec(&env)
            .map(|v| v.len())
            .unwrap_or(usize::MAX);
        if bytes_len > MAX_AUDIT_JSON_BYTES {
            env.report.issues.pop();
            env.report.more = total_n.saturating_sub(env.report.issues.len());
            break;
        }
    }

    if serde_json::to_vec(&env).map(|v| v.len()).unwrap_or(0) > MAX_AUDIT_JSON_BYTES {
        env.report.frames = None;
    }

    Ok(env)
}

fn level_rank(level: &str) -> u8 {
    match level {
        "fail" => 0,
        "incomplete" => 1,
        "review" => 2,
        _ => 3,
    }
}

fn make_issue(code: &str, level: &str, src: &str, evidence: &str, a: &str) -> AuditIssue {
    AuditIssue {
        code: code.to_owned(),
        level: level.to_owned(),
        src: src.to_owned(),
        evidence: evidence.to_owned(),
        a: sanitize_id(a),
        b: None,
        text_a: None,
        text_b: None,
        short: None,
        box_a: None,
        box_b: None,
        at: None,
        q: None,
        iou: None,
        cover: None,
        overlap_px2: None,
        depth_px: None,
        over_px: None,
        length_px: None,
        pt: None,
        font: None,
        gap_px: None,
        step_ratio: None,
        rule: None,
        span: None,
        reason: None,
    }
}

#[cfg(test)]
mod embedded_views {
    use super::run_audit;

    #[test]
    fn image_only_svg_needs_native_layer_evidence_and_the_expected_count() {
        let png = include_bytes!("../benchmarks/png/03-line.png");
        let image = br#"<svg viewBox="0 0 2400 1701"><image width="2400" height="1701"/></svg>"#;
        let empty = br#"<svg viewBox="0 0 2400 1701"></svg>"#;
        let issues = |svg: &[u8], native, expected| {
            run_audit(png, Some(svg), None, "pre1", 140., Some(expected), native)
                .unwrap()
                .report
                .issues
                .into_iter()
                .map(|issue| issue.code)
                .collect::<Vec<_>>()
        };
        let ok = issues(image, Some(1), 1);
        assert!(ok.iter().any(|code| code == "RASTER_3D"));
        assert!(!ok.iter().any(|code| code == "LAYER_COUNT_MISMATCH"));
        for rejected in [
            issues(image, None, 1),
            issues(image, Some(1), 2),
            issues(empty, Some(1), 1),
        ] {
            assert!(rejected.iter().any(|code| code == "LAYER_COUNT_MISMATCH"));
        }
    }
}
