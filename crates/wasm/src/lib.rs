//! ブラウザ向けのバインディング。JavaScript側は `web/engine.js`。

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
/// `pointer` と `bytes` は [`allocate`] のもので、まだ解放していないこと。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn release(pointer: *mut u8, bytes: usize) {
    drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(pointer, bytes)) });
}

/// 文字の見本からエンジンを作る。見本に誤りがあれば null を返す。
///
/// `glyphs` は、文字ごとに「コードポイント」と「送り幅」を並べた u32 の列。
///
/// # Safety
/// `glyphs` は `count * 2` 個の u32、`coverage` は `coverage_bytes` バイトを指すこと。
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
/// `session` は [`session_new`] のもので、まだ解放していないこと。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_free(session: *mut Session) {
    drop(unsafe { Box::from_raw(session) });
}

/// エンジンの中での文字の番号順に、コードポイントを `out` に書く。
///
/// # Safety
/// `out` は、渡した文字の数だけの u32 を書ける場所を指すこと。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn session_chars(session: &Session, out: *mut u32) {
    let glyphs = session.engine.sheet().glyphs();
    let out = unsafe { slice::from_raw_parts_mut(out, glyphs.len()) };
    out.iter_mut().zip(glyphs).for_each(|(out, glyph)| *out = glyph.ch as u32);
}

/// 絵の1点が、文字の何ピクセルにあたるか。
#[unsafe(no_mangle)]
pub extern "C" fn session_grain(session: &Session) -> usize {
    session.engine.sheet().grain()
}

/// 1行ぶんの絵の高さ。
#[unsafe(no_mangle)]
pub extern "C" fn session_dots(session: &Session) -> usize {
    session.engine.sheet().dots()
}

/// RGBAの画素を書き込む場所。大きさを変えると場所も変わる。
#[unsafe(no_mangle)]
pub extern "C" fn session_input(session: &mut Session, width: usize, height: usize) -> *mut u8 {
    session.width = width;
    session.rgba.resize(width * height * 4, 0);
    session.rgba.as_mut_ptr()
}

/// 変換の設定を書き込む場所。並びは `web/engine.js` の `LEVELS` と同じ。
#[unsafe(no_mangle)]
pub extern "C" fn session_levels(session: &mut Session) -> *mut f32 {
    session.levels.as_mut_ptr()
}

/// 書き込まれた画素の、`parts` 行ごとに `part` 行目を変換し、置いた文字の数を返す。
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

/// 行ごとの、`session_placed` での終わりの位置。
#[unsafe(no_mangle)]
pub extern "C" fn session_row_ends(session: &Session) -> *const usize {
    session.engine.art().row_ends().as_ptr()
}

#[unsafe(no_mangle)]
pub extern "C" fn session_rows(session: &Session) -> usize {
    session.engine.art().row_ends().len()
}

/// 直前の変換で文字に写そうとした絵。f32が「幅 × 行数 × `session_dots`」だけ並ぶ。
#[unsafe(no_mangle)]
pub extern "C" fn session_target(session: &Session) -> *const f32 {
    session.engine.target().as_ptr()
}

/// 直前の変換の `row` 行目の `x` に向いている文字を、点数の高い順に `glyphs` と `scores` に書き、その数を返す。
///
/// # Safety
/// `glyphs` と `scores` は、どちらも `count` 個ぶん書ける場所を指すこと。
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
