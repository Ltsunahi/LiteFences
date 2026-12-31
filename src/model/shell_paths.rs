// Shell 多字符串中每条路径以零结束，整个列表再补一个零。
pub(crate) fn path_list<I: IntoIterator<Item = u16>>(
    paths: impl IntoIterator<Item = I>,
) -> Option<Vec<u16>> {
    let mut buf = Vec::new();
    for path in paths {
        let start = buf.len();
        for unit in path {
            if unit == 0 {
                return None;
            }
            buf.push(unit);
        }
        if buf.len() == start {
            return None;
        }
        buf.push(0);
    }
    if buf.is_empty() {
        return None;
    }
    buf.push(0);
    Some(buf)
}

#[test]
fn shell_list_preserves_utf16_and_terminates_twice() {
    let paths = ["C:/甲", "D:/📁"];
    assert_eq!(
        path_list(paths.map(str::encode_utf16)),
        Some("C:/甲\0D:/📁\0\0".encode_utf16().collect())
    );
    assert_eq!(
        path_list(["C:/甲".encode_utf16()]),
        Some("C:/甲\0\0".encode_utf16().collect())
    );
    assert_eq!(path_list(std::iter::empty::<Vec<u16>>()), None);
    assert_eq!(path_list(["".encode_utf16()]), None);
    assert_eq!(path_list(["a\0b".encode_utf16()]), None);
}
