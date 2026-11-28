use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub struct Colour(pub u32);

impl Colour {
    pub const TRANSPARENT: Self = Self(0);
    pub const WHITE: Self = Self(0xFFFF_FFFF);

    pub const fn rgb(value: u32) -> Self {
        Self(0xFF00_0000 | value)
    }

    pub const fn alpha(self) -> u8 {
        (self.0 >> 24) as u8
    }

    pub const fn red(self) -> u8 {
        (self.0 >> 16) as u8
    }

    pub const fn green(self) -> u8 {
        (self.0 >> 8) as u8
    }

    pub const fn blue(self) -> u8 {
        self.0 as u8
    }

    pub fn faded(self, opacity: f32) -> Self {
        let alpha = (f32::from(self.alpha()) * opacity.clamp(0.0, 1.0)).round() as u32;
        Self(self.0 & 0x00FF_FFFF | alpha << 24)
    }

    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let Some(digits) = text.strip_prefix('#') else {
            return named(text);
        };
        if !digits.is_ascii() {
            return None;
        }
        let value = u32::from_str_radix(digits, 16).ok()?;
        match digits.len() {
            3 => {
                let spread = |nibble: u32| (nibble & 0xF) * 0x11;
                Some(Self::rgb(
                    spread(value >> 8) << 16 | spread(value >> 4) << 8 | spread(value),
                ))
            }
            6 => Some(Self::rgb(value)),
            8 => Some(Self(value)),
            _ => None,
        }
    }
}

impl std::fmt::Display for Colour {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.alpha() == 0xFF {
            write!(f, "#{:06x}", self.0 & 0x00FF_FFFF)
        } else {
            write!(f, "#{:08x}", self.0)
        }
    }
}

impl Serialize for Colour {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Colour {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text)
            .ok_or_else(|| serde::de::Error::custom(format!("\"{text}\" is not a colour")))
    }
}

const PAGE_PALETTE: [(&str, u32); 68] = [
    ("Color1", 0x006D3D),
    ("Color2", 0x008FA2),
    ("Color3", 0x0077AD),
    ("Color4", 0xB54C39),
    ("Color5", 0x939393),
    ("Color6", 0x6288B9),
    ("Color7", 0xBC6700),
    ("Color8", 0x5B7D1E),
    ("Color9", 0x8E2530),
    ("Color10", 0x554B95),
    ("Color11", 0xA8A872),
    ("Color12", 0x927000),
    ("Color13", 0x008569),
    ("Color14", 0xA96DAD),
    ("Color15", 0x5A008A),
    ("Color16", 0x0F5F39),
    ("Color17", 0x68210A),
    ("Color18", 0x999800),
    ("Color19", 0x686868),
    ("Color20", 0xAF8600),
    ("Color21", 0x00B5CC),
    ("Color22", 0xF9BF3B),
    ("Color23", 0x1E8BC3),
    ("Color24", 0x23CBA7),
    ("Color25", 0xF5E653),
    ("Color26", 0xD5B8FF),
    ("Color27", 0xEC644B),
    ("Color28", 0x90C695),
    ("Color29", 0xE47833),
    ("Color30", 0x947CB0),
    ("Color31", 0xBFBFBF),
    ("Color32", 0x89C4F4),
    ("Color33", 0xFDE3A7),
    ("Color34", 0xBE90D4),
    ("Color35", 0x86E2D5),
    ("Color36", 0xF4F776),
    ("Color37", 0xD2527F),
    ("Color38", 0xD2D7D3),
    ("Color39", 0xF1A9A0),
    ("Color40", 0xAF7B75),
    ("Color41", 0x0D161E),
    ("Color42", 0x13222D),
    ("Color43", 0x1C3042),
    ("Color44", 0x264259),
    ("Color45", 0x365E7F),
    ("Color46", 0x04BAF0),
    ("Color47", 0xFFB300),
    ("Color48", 0x598DD7),
    ("Color49", 0x3F9692),
    ("Color50", 0x54FFF1),
    ("Color51", 0xBF5C2C),
    ("Color52", 0x1BC98E),
    ("Color53", 0xE64759),
    ("Color54", 0x72BE69),
    ("Color55", 0xE4D836),
    ("ProfileAutoColor", 0x242424),
    ("Profile1Color", 0x0061BC),
    ("Profile2Color", 0xC4001D),
    ("Profile3Color", 0x0FB700),
    ("Profile4Color", 0xBB8D27),
    ("Gray1", 0x333333),
    ("Gray2", 0x7F7F7F),
    ("Gray3", 0x9D9D9D),
    ("Gray4", 0x212121),
    ("Gray5", 0xB9B9B9),
    ("Gray6", 0xB9B9B9),
    ("Gray7", 0xD8D8D9),
    ("Gray8", 0xE0E0E0),
];

pub fn page_colour(resource: &str) -> Option<Colour> {
    let name = match resource.strip_prefix("GrayBrush") {
        Some(number) => format!("Gray{number}"),
        None => resource
            .strip_suffix("Brush")
            .unwrap_or(resource)
            .to_string(),
    };
    PAGE_PALETTE
        .iter()
        .find(|(known, _)| *known == name)
        .map(|&(_, value)| Colour::rgb(value))
}

const NAMED: [(&str, u32); 141] = [
    ("aliceblue", 0xF0F8FF),
    ("antiquewhite", 0xFAEBD7),
    ("aqua", 0x00FFFF),
    ("aquamarine", 0x7FFFD4),
    ("azure", 0xF0FFFF),
    ("beige", 0xF5F5DC),
    ("bisque", 0xFFE4C4),
    ("black", 0x000000),
    ("blanchedalmond", 0xFFEBCD),
    ("blue", 0x0000FF),
    ("blueviolet", 0x8A2BE2),
    ("brown", 0xA52A2A),
    ("burlywood", 0xDEB887),
    ("cadetblue", 0x5F9EA0),
    ("chartreuse", 0x7FFF00),
    ("chocolate", 0xD2691E),
    ("coral", 0xFF7F50),
    ("cornflowerblue", 0x6495ED),
    ("cornsilk", 0xFFF8DC),
    ("crimson", 0xDC143C),
    ("cyan", 0x00FFFF),
    ("darkblue", 0x00008B),
    ("darkcyan", 0x008B8B),
    ("darkgoldenrod", 0xB8860B),
    ("darkgray", 0xA9A9A9),
    ("darkgreen", 0x006400),
    ("darkkhaki", 0xBDB76B),
    ("darkmagenta", 0x8B008B),
    ("darkolivegreen", 0x556B2F),
    ("darkorange", 0xFF8C00),
    ("darkorchid", 0x9932CC),
    ("darkred", 0x8B0000),
    ("darksalmon", 0xE9967A),
    ("darkseagreen", 0x8FBC8F),
    ("darkslateblue", 0x483D8B),
    ("darkslategray", 0x2F4F4F),
    ("darkturquoise", 0x00CED1),
    ("darkviolet", 0x9400D3),
    ("deeppink", 0xFF1493),
    ("deepskyblue", 0x00BFFF),
    ("dimgray", 0x696969),
    ("dodgerblue", 0x1E90FF),
    ("firebrick", 0xB22222),
    ("floralwhite", 0xFFFAF0),
    ("forestgreen", 0x228B22),
    ("fuchsia", 0xFF00FF),
    ("gainsboro", 0xDCDCDC),
    ("ghostwhite", 0xF8F8FF),
    ("gold", 0xFFD700),
    ("goldenrod", 0xDAA520),
    ("gray", 0x808080),
    ("green", 0x008000),
    ("greenyellow", 0xADFF2F),
    ("honeydew", 0xF0FFF0),
    ("hotpink", 0xFF69B4),
    ("indianred", 0xCD5C5C),
    ("indigo", 0x4B0082),
    ("ivory", 0xFFFFF0),
    ("khaki", 0xF0E68C),
    ("lavender", 0xE6E6FA),
    ("lavenderblush", 0xFFF0F5),
    ("lawngreen", 0x7CFC00),
    ("lemonchiffon", 0xFFFACD),
    ("lightblue", 0xADD8E6),
    ("lightcoral", 0xF08080),
    ("lightcyan", 0xE0FFFF),
    ("lightgoldenrodyellow", 0xFAFAD2),
    ("lightgray", 0xD3D3D3),
    ("lightgreen", 0x90EE90),
    ("lightpink", 0xFFB6C1),
    ("lightsalmon", 0xFFA07A),
    ("lightseagreen", 0x20B2AA),
    ("lightskyblue", 0x87CEFA),
    ("lightslategray", 0x778899),
    ("lightsteelblue", 0xB0C4DE),
    ("lightyellow", 0xFFFFE0),
    ("lime", 0x00FF00),
    ("limegreen", 0x32CD32),
    ("linen", 0xFAF0E6),
    ("magenta", 0xFF00FF),
    ("maroon", 0x800000),
    ("mediumaquamarine", 0x66CDAA),
    ("mediumblue", 0x0000CD),
    ("mediumorchid", 0xBA55D3),
    ("mediumpurple", 0x9370DB),
    ("mediumseagreen", 0x3CB371),
    ("mediumslateblue", 0x7B68EE),
    ("mediumspringgreen", 0x00FA9A),
    ("mediumturquoise", 0x48D1CC),
    ("mediumvioletred", 0xC71585),
    ("midnightblue", 0x191970),
    ("mintcream", 0xF5FFFA),
    ("mistyrose", 0xFFE4E1),
    ("moccasin", 0xFFE4B5),
    ("navajowhite", 0xFFDEAD),
    ("navy", 0x000080),
    ("oldlace", 0xFDF5E6),
    ("olive", 0x808000),
    ("olivedrab", 0x6B8E23),
    ("orange", 0xFFA500),
    ("orangered", 0xFF4500),
    ("orchid", 0xDA70D6),
    ("palegoldenrod", 0xEEE8AA),
    ("palegreen", 0x98FB98),
    ("paleturquoise", 0xAFEEEE),
    ("palevioletred", 0xDB7093),
    ("papayawhip", 0xFFEFD5),
    ("peachpuff", 0xFFDAB9),
    ("peru", 0xCD853F),
    ("pink", 0xFFC0CB),
    ("plum", 0xDDA0DD),
    ("powderblue", 0xB0E0E6),
    ("purple", 0x800080),
    ("red", 0xFF0000),
    ("rosybrown", 0xBC8F8F),
    ("royalblue", 0x4169E1),
    ("saddlebrown", 0x8B4513),
    ("salmon", 0xFA8072),
    ("sandybrown", 0xF4A460),
    ("seagreen", 0x2E8B57),
    ("seashell", 0xFFF5EE),
    ("sienna", 0xA0522D),
    ("silver", 0xC0C0C0),
    ("skyblue", 0x87CEEB),
    ("slateblue", 0x6A5ACD),
    ("slategray", 0x708090),
    ("snow", 0xFFFAFA),
    ("springgreen", 0x00FF7F),
    ("steelblue", 0x4682B4),
    ("tan", 0xD2B48C),
    ("teal", 0x008080),
    ("thistle", 0xD8BFD8),
    ("tomato", 0xFF6347),
    ("transparent", 0x000000),
    ("turquoise", 0x40E0D0),
    ("violet", 0xEE82EE),
    ("wheat", 0xF5DEB3),
    ("white", 0xFFFFFF),
    ("whitesmoke", 0xF5F5F5),
    ("yellow", 0xFFFF00),
    ("yellowgreen", 0x9ACD32),
];

fn named(name: &str) -> Option<Colour> {
    let lower = name.to_ascii_lowercase();
    if lower == "transparent" {
        return Some(Colour::TRANSPARENT);
    }
    NAMED
        .iter()
        .find(|(known, _)| *known == lower)
        .map(|&(_, value)| Colour::rgb(value))
}
