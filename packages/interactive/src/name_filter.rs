//! 目录选择器两端使用相同的名称与拼音匹配规则。
use ib_matcher::matcher::{IbMatcher, PinyinMatchConfig};
use std::sync::LazyLock;

pub(crate) const MAX_FILTER_CHARS: usize = 256;

pub(crate) fn name_filter(text: &str) -> impl Fn(&str) -> bool + use<> {
    static PINYIN: LazyLock<PinyinMatchConfig> = LazyLock::new(PinyinMatchConfig::default);
    let pattern = text.replace(' ', "").to_ascii_lowercase();
    let matcher = IbMatcher::builder(pattern.as_str())
        .pinyin(PINYIN.shallow_clone())
        .is_pattern_partial(true)
        .build();
    move |name: &str| {
        if name.contains(' ') {
            matcher.is_match(name.replace(' ', "").as_str())
        } else {
            matcher.is_match(name)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picker_name_filter_matches_partial_syllables_and_mixed_names() {
        for query in [
            "资料",
            "zl",
            "GZZL",
            "gongz",
            "gongzuo",
            "工zuo",
            "rust2026gz",
            "ST20",
        ] {
            assert!(name_filter(query)("Rust 2026工作资料"), "{query}");
        }
        assert!(name_filter("cqly")("重庆旅游"));
        assert!(name_filter("a.1_")("A.1_目录"));
        assert!(!name_filter("a.1_")("Ab1_目录"));
        assert!(!name_filter("工作")("资料"));
    }
}
