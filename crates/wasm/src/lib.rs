//! Bindings for the browser. The JavaScript side is `web/engine.js`.

use std::slice;

use kumiji::{Engine, Glyph, Options, Placed, Sheet, Style, luma_from_rgba};

pub struct Session {
    engine: Engine,
    rgba: Vec<u8>,
    luma: Vec<u8>,
    width: usize,
    levels: [f32; 8],
}

#[unsafe(no_mangle)]
pub extern "C" fn allocate(bytes: usize) -> *mut u8 {
    Box::into_raw(vec![0u8; bytes].into_boxed_slice()) as *mut u8
}

/// # Safety
/// `pointer` and `bytes` must come from [`allocate`] and must not have been released yet.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn release(pointer: *mut u8, bytes: usize) {
    drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(pointer, bytes)) });
}

/// Creates an engine from a glyph sheet. Returns null if the sheet is invalid.
///
/// `glyphs` is a sequence of u32 values: a code point and an advance width for each character.
///
/// # Safety
/// `glyphs` must point to `count * 2` u32 values and `coverage` to `coverage_bytes` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_new(
    height: usize,
    glyphs: *const u32,
    count: usize,
    coverage: *const u8,
    coverage_bytes: usize,
) -> *mut Session {
    let glyphs = unsafe { slice::from_raw_parts(glyphs, count * 2) };
    let coverage = unsafe { slice::from_raw_parts(coverage, coverage_bytes) };
    let glyphs = glyphs
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&[code, advance]| {
            Some(Glyph { ch: char::from_u32(code)?, advance: advance.try_into().ok()? })
        })
        .collect::<Option<Vec<_>>>();
    match glyphs.map(|glyphs| Sheet::new(height, glyphs, coverage)) {
        Some(Ok(sheet)) => Box::into_raw(Box::new(Session {
            engine: Engine::new(sheet),
            rgba: Vec::new(),
            luma: Vec::new(),
            width: 0,
            levels: [0.0; 8],
        })),
        _ => std::ptr::null_mut(),
    }
}

/// # Safety
/// `session` must come from [`session_new`] and must not have been freed yet.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_free(session: *mut Session) {
    drop(unsafe { Box::from_raw(session) });
}

/// Writes the code points to `out`, in the order of the engine's glyph indices.
///
/// # Safety
/// `out` must point to space for as many u32 values as there were characters passed in.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_chars(session: &Session, out: *mut u32) {
    let glyphs = session.engine.sheet().glyphs();
    let out = unsafe { slice::from_raw_parts_mut(out, glyphs.len()) };
    out.iter_mut().zip(glyphs).for_each(|(out, glyph)| *out = glyph.ch as u32);
}

/// How many glyph pixels one dot of the picture covers.
#[unsafe(no_mangle)]
pub extern "C" fn session_grain(session: &Session) -> usize {
    session.engine.sheet().grain()
}

/// Picture height of one row.
#[unsafe(no_mangle)]
pub extern "C" fn session_dots(session: &Session) -> usize {
    session.engine.sheet().dots()
}

/// Where to write the RGBA pixels. Changing the size also moves the location.
#[unsafe(no_mangle)]
pub extern "C" fn session_input(session: &mut Session, width: usize, height: usize) -> *mut u8 {
    session.width = width;
    session.rgba.resize(width * height * 4, 0);
    session.rgba.as_mut_ptr()
}

/// Where to write the conversion settings, in the same order as `LEVELS` in `web/engine.js`.
#[unsafe(no_mangle)]
pub extern "C" fn session_levels(session: &mut Session) -> *mut f32 {
    session.levels.as_mut_ptr()
}

/// Converts row `part` out of every `parts` rows of the written pixels and returns the number of
/// placed characters.
#[unsafe(no_mangle)]
pub extern "C" fn session_convert(
    session: &mut Session,
    style: u32,
    invert: bool,
    part: usize,
    parts: usize,
) -> usize {
    let style = match style {
        0 => Style::Line,
        1 => Style::Tone,
        3 => Style::Shade,
        _ => Style::Ramp,
    };
    luma_from_rgba(&session.rgba, &mut session.luma);
    let [detail, prune, outline, brightness, contrast, ink, whitespace, stability] = session.levels;
    let options = Options {
        style,
        detail,
        prune,
        outline,
        brightness,
        contrast,
        ink,
        whitespace,
        stability,
        invert,
    };
    session.engine.convert_part(&session.luma, session.width, &options, part, parts).placed().len()
}

#[unsafe(no_mangle)]
pub extern "C" fn session_placed(session: &Session) -> *const Placed {
    session.engine.art().placed().as_ptr()
}

/// Where each row ends in `session_placed`.
#[unsafe(no_mangle)]
pub extern "C" fn session_row_ends(session: &Session) -> *const usize {
    session.engine.art().row_ends().as_ptr()
}

#[unsafe(no_mangle)]
pub extern "C" fn session_rows(session: &Session) -> usize {
    session.engine.art().row_ends().len()
}

/// The target of the last conversion: f32 values, width times row count times `session_dots` of
/// them.
#[unsafe(no_mangle)]
pub extern "C" fn session_target(session: &Session) -> *const f32 {
    session.engine.target().as_ptr()
}

/// Writes the characters best suited to `x` in row `row` of the last conversion to `glyphs` and
/// `scores`, highest score first, and returns how many were written.
///
/// # Safety
/// `glyphs` and `scores` must each point to space for `count` values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_candidates(
    session: &mut Session,
    row: usize,
    x: usize,
    glyphs: *mut u32,
    scores: *mut f32,
    count: usize,
) -> usize {
    let found = session.engine.candidates(row, x, count);
    let glyphs = unsafe { slice::from_raw_parts_mut(glyphs, count) };
    let scores = unsafe { slice::from_raw_parts_mut(scores, count) };
    for ((glyph, score), found) in glyphs.iter_mut().zip(scores).zip(&found) {
        (*glyph, *score) = *found;
    }
    found.len()
}
