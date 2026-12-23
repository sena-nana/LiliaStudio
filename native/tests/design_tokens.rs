//! 视图里的间距、圆角、字号和颜色只能来自主题；宽高属于版面尺寸，可以写数值。

use std::{fs, path::Path};

/// 注释不参与检查。
fn code(line: &str) -> &str {
    line.split("//").next().unwrap_or_default()
}

fn has_pixels(value: &str) -> bool {
    value.split([' ', ',']).any(|part| {
        part.strip_suffix("px")
            .is_some_and(|number| number.parse::<f32>().is_ok_and(|number| number != 0.0))
    })
}

fn problem(line: &str) -> Option<&'static str> {
    let line = code(line);
    let styled = ["gap", "padding", "margin", "radius", "font-size"];
    for declaration in line.split(['{', ';', '}']) {
        let Some((name, value)) = declaration.split_once(':') else {
            continue;
        };
        let name = name.trim();
        if styled.iter().any(|property| name.contains(property)) && has_pixels(value) {
            return Some("间距、圆角和字号用主题变量");
        }
    }
    let hex = line.split('#').skip(1).any(|rest| {
        let digits = rest.chars().take_while(char::is_ascii_hexdigit).count();
        matches!(digits, 3 | 6 | 8)
    });
    if hex || line.contains("rgb(") || line.contains("rgba(") || line.contains("rgb8(") {
        return Some("颜色用语义色");
    }
    let literal = |call: &str| {
        line.split(call)
            .skip(1)
            .any(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
    };
    if literal(".gap(") || literal(".radius(") || literal(".font_size(") {
        return Some("间距、圆角和字号用主题变量");
    }
    None
}

#[test]
fn views_take_their_sizes_and_colours_from_the_theme() {
    let views = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/views");
    let mut problems = Vec::new();
    for entry in fs::read_dir(views).unwrap() {
        let path = entry.unwrap().path();
        let source = fs::read_to_string(&path).unwrap();
        for (index, line) in source.lines().enumerate() {
            if let Some(reason) = problem(line) {
                let file = path.file_name().unwrap().to_string_lossy();
                problems.push(format!("{file}:{} {reason}：{}", index + 1, line.trim()));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn the_check_itself_catches_raw_values() {
    for line in [
        "css! { gap: 7px; }",
        "css! { padding: 0 theme(space-md) 0 28px; }",
        "css! { color: #ff0000; }",
        ".gap(6.0)",
    ] {
        assert!(problem(line).is_some(), "{line}");
    }
    for line in [
        "css! { gap: theme(space-md); width: 320px; }",
        "// 间距 gap: 7px",
    ] {
        assert!(problem(line).is_none(), "{line}");
    }
}
