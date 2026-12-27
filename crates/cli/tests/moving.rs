use kumiji::{Engine, Options, Style};
use kumiji_cli::sheet;

#[test]
fn a_moving_line_leaves_no_glyphs_behind() {
    let (width, rows) = (192, 6);
    for (style, stability) in [(Style::Line, 0.3), (Style::Line, 0.5), (Style::Shade, 0.5)] {
        let options = Options { style, stability, ..Options::default() };
        let mut engine = Engine::new(sheet().unwrap());
        let mut most = 0;
        for left in 50..170 {
            let height = rows * engine.sheet().dots();
            let picture: Vec<u8> = (0..width * height)
                .map(|i| if (left..left + 2).contains(&(i % width)) { 0 } else { 255 })
                .collect();
            engine.convert(&picture, width, &options);
            most = most.max(engine.text().chars().filter(|ch| !ch.is_whitespace()).count());
        }
        assert!(most <= rows * 2 + 2, "{style:?} {stability}: {most}");
    }
}
