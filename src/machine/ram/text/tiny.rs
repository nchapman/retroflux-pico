//! Original three-by-five lettering. Each octal digit sketches one row,
//! top to bottom, with the left stroke worth 4 and the right stroke 1.

const CAPS: [u16; 26] = [
    0o25755, 0o65656, 0o34443, 0o65556, 0o74647, 0o74644, // A-F
    0o34553, 0o55755, 0o72227, 0o11152, 0o55655, 0o44447, // G-L
    0o57755, 0o65755, 0o25552, 0o65644, 0o25573, 0o65655, // M-R
    0o34216, 0o72222, 0o55552, 0o55522, 0o55775, 0o55255, // S-X
    0o55222, 0o71247,
];
const SMALL: [u16; 26] = [
    0o06137, 0o44656, 0o03443, 0o11353, 0o02564, 0o12722, 0o07536, 0o44655, 0o20223, 0o10152,
    0o44565, 0o62223, 0o05775, 0o06555, 0o02552, 0o06564, 0o03531, 0o03444, 0o03421, 0o27221,
    0o05553, 0o05552, 0o05575, 0o05225, 0o05532, 0o07127,
];
const DIGITS: [u16; 10] = [
    0o75557, 0o26227, 0o61247, 0o61216, 0o55711, 0o74616, 0o24652, 0o71122, 0o25252, 0o25312,
];

pub(super) fn rows(code: u8) -> [u8; 8] {
    let sketch = match code {
        b'A'..=b'Z' => CAPS[usize::from(code - b'A')],
        b'a'..=b'z' => SMALL[usize::from(code - b'a')],
        b'0'..=b'9' => DIGITS[usize::from(code - b'0')],
        b' ' => 0,
        b'!' => 0o22202,
        b'"' => 0o55000,
        b'#' => 0o57575,
        b'$' => 0o23632,
        b'%' => 0o51245,
        b'&' => 0o25253,
        b'\'' => 0o22000,
        b'(' => 0o12221,
        b')' => 0o42224,
        b'*' => 0o05250,
        b'+' => 0o02720,
        b',' => 0o00024,
        b'-' => 0o00700,
        b'.' => 0o00002,
        b'/' => 0o11244,
        b':' => 0o02020,
        b';' => 0o02024,
        b'<' => 0o12421,
        b'=' => 0o07070,
        b'>' => 0o42124,
        b'?' => 0o61202,
        b'@' => 0o25743,
        b'[' => 0o32223,
        b'\\' => 0o44211,
        b']' => 0o62226,
        b'^' => 0o25000,
        b'_' => 0o00007,
        b'`' => 0o42000,
        b'{' => 0o32423,
        b'|' => 0o22222,
        b'}' => 0o62126,
        b'~' => 0o03600,
        _ => 0o75257, // Missing character, including extended symbols.
    };
    let mut rows = [0; 8];
    for (i, row) in rows[..5].iter_mut().enumerate() {
        *row = ((sketch >> (12 - 3 * i)) as u8).reverse_bits() >> 5;
    }
    rows
}
