//! Pure browser drawing and decoding helpers shared by the guest and host tests.
#![no_std]
extern crate alloc;

pub mod css;
pub mod image;
pub mod svg;

#[cfg(test)]
mod tests {
    use super::*;
    use yarixos_gfx::Color;
    use yarixos_html::tokenizer::{Attr, Tag};

    #[test]
    fn responsive_theme_and_nested_selectors() {
        let tag = Tag {
            name: "h1".into(),
            ..Tag::default()
        };
        let parents = [
            ("section".into(), "hero shell".into()),
            ("div".into(), "".into()),
        ];
        for (width, size, wide) in [(400, 48, false), (1000, 74, true), (1600, 96, true)] {
            let mut sheet = css::Sheet::new(width);
            sheet.add("@import 'reset.css'; :root{--accent:var(--cyan);--cyan:#00e5ff;--spacing:2vw} *{box-sizing:border-box} .hero h1{color:var(--accent);font-size:clamp(3rem,7.4vw,6rem);line-height:.95;padding:clamp(1rem,var(--spacing),2rem) 0} .hero>h1{color:red} @media(min-width:950px){.hero div>h1{text-transform:uppercase}} @media(width<950px){h1{font-weight:700}}");
            let rule = sheet.get_in(&tag, &parents);
            assert!(sheet.border_box);
            assert_eq!(rule.fg, Some(Color::hex(0x00e5ff)));
            assert_eq!(rule.size, Some(size));
            assert_eq!(rule.ratio, Some(95));
            assert_eq!(rule.uppercase.unwrap_or(false), wide);
            assert_eq!(rule.bold.unwrap_or(false), !wide);
            assert_eq!(
                rule.frame.padding[0],
                Some(css::Size::Px((width / 50).clamp(16, 32) as i16))
            );
        }
    }

    #[test]
    fn gradient_text_and_alpha() {
        let mut sheet = css::Sheet::new(1100);
        sheet.add("span{display:inline-block;background:linear-gradient(90deg,#fff,#0ef 25%,#90f);background-clip:text;color:transparent}");
        let rule = sheet.get(&Tag {
            name: "span".into(),
            ..Tag::default()
        });
        assert_eq!(rule.fg, Some(Color::hex(0x00eeff)));
        assert_eq!(rule.bg, None);
        assert_eq!(css::color("rgba(0, 238, 255, .4)"), css::color("#0ef6"));
    }

    #[test]
    fn mixed_grid_minima() {
        let grid = css::Tracks::parse("minmax(0,1.08fr) minmax(320px,.92fr)").unwrap();
        assert_eq!(grid.sizes(1040, 40, 2, |x| x), [540, 460]);
        assert_eq!(grid.sizes(640, 40, 2, |x| x), [280, 320]);
        let grid = css::Tracks::parse("repeat(auto-fit,minmax(min(100%,280px),1fr))").unwrap();
        assert_eq!(grid.sizes(200, 20, 3, |x| x), [200]);
    }

    #[test]
    fn svg_viewbox_and_group_fill() {
        let image = image::decode(
            br##"<svg width="80" height="40" viewBox="0 0 20 20">
        <g fill="#369"><path d="M0 0 h20 v20 h-20 Z"/></g>
        <circle cx="10" cy="10" r="3" fill="red"/></svg>"##,
            3200,
        )
        .unwrap();
        assert_eq!((image.w, image.h), (80, 40));
        assert_eq!(image.pixels[20 * 80 + 5], 0);
        assert_eq!(image.pixels[20 * 80 + 28], Color::hex(0x336699).0);
        assert_eq!(image.pixels[20 * 80 + 40], Color::hex(0xff0000).0);
        assert!(
            image::decode(
                br#"<svg width="4096" height="4096"><circle r="50"/></svg>"#,
                3200
            )
            .is_none()
        );
    }

    #[test]
    fn css_specificity_and_lengths() {
        let mut sheet = css::Sheet::default();
        sheet.add("p.notice {color:rgb(30, 60, 90); font-size:1.5rem; max-width:320px} .notice {color:red} p {line-height:32px}");
        let t = Tag {
            name: "p".into(),
            attrs: alloc::vec![Attr {
                name: "class".into(),
                value: "notice large".into(),
                truncated: false
            }],
            ..Tag::default()
        };
        let s = sheet.get(&t);
        assert_eq!(s.fg, Some(Color::rgb(30, 60, 90)));
        assert_eq!(
            (s.size, s.max_width, s.line_height),
            (Some(24), Some(css::Size::Px(320)), Some(32))
        );
    }
}

#[cfg(test)]
mod boxes {
    use crate::css::{Justify, Sheet, Size};
    use yarixos_gfx::{Color, Rect, Surface};
    use yarixos_html::tokenizer::Tag;
    #[test]
    fn card_edges_and_pixels() {
        let mut sheet = Sheet::default();
        sheet.add("div { margin: 4px auto; padding: 1rem 2px 3px; padding-left:7px; border: 3px solid #369; border-radius: 9px; background: white; display:flex; gap:8px }");
        let s = sheet.get(&Tag {
            name: "div".into(),
            ..Tag::default()
        });
        let f = s.frame;
        assert_eq!(
            f.margin,
            [
                Some(Size::Px(4)),
                Some(Size::Auto),
                Some(Size::Px(4)),
                Some(Size::Auto)
            ]
        );
        assert_eq!(f.padding, [16, 2, 3, 7].map(|n| Some(Size::Px(n))));
        assert_eq!((f.solid, f.flex, f.gap), (Some(true), Some(true), Some(8)));
        let mut dst = Surface::new(48, 32);
        s.draw_box(
            &mut dst.canvas(),
            Rect::new(0, 0, 48, 32),
            f.radius.unwrap() as f32,
            f.border.unwrap() as i32,
            Color::hex(0),
        );
        assert_eq!(dst.pixel(0, 0), Some(0));
        assert_eq!(dst.pixel(24, 1), Some(Color::hex(0x336699).0));
        assert_eq!(dst.pixel(24, 16), Some(Color::hex(0xffffff).0));
    }
    #[test]
    fn flex_distribution() {
        assert_eq!(Justify::Between.spacing(60, 1), (0, 0));
        assert_eq!(Justify::Between.spacing(60, 3), (0, 30));
        assert_eq!(Justify::Around.spacing(60, 3), (10, 20));
        assert_eq!(Justify::Evenly.spacing(60, 3), (15, 15));
    }
}
