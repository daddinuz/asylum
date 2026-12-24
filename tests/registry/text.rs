// SPDX-License-Identifier: MIT

use super::Text;

#[test]
fn copied_text_uses_inline_storage_through_22_bytes() {
    for len in [21, 22, 23] {
        for suffix in ["a", "é", "🦀"] {
            let input = "x".repeat(len - suffix.len()) + suffix;
            let text = Text::copy_from(&input);

            if len <= 22 {
                assert!(matches!(text, Text::Inline { .. }), "{input:?}");
            } else {
                assert!(matches!(text, Text::Owned(_)), "{input:?}");
            }
            assert_eq!(text.as_str(), input);
        }
    }
}
