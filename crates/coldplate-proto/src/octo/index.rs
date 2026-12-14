macro_rules! index_type {
    ($(#[$doc:meta])* $name:ident, $count:expr) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(u8);

        impl $name {
            pub const COUNT: usize = $count;

            pub fn new(index: usize) -> Option<Self> {
                (index < Self::COUNT).then_some(Self(index as u8))
            }

            pub fn from_number(number: usize) -> Option<Self> {
                number.checked_sub(1).and_then(Self::new)
            }

            pub fn index(self) -> usize {
                usize::from(self.0)
            }

            pub fn number(self) -> usize {
                self.index() + 1
            }

            pub fn all() -> impl Iterator<Item = Self> {
                (0..Self::COUNT).map(|index| Self(index as u8))
            }
        }
    };
}

index_type!(Fan, crate::catalogue::octo::FANS);
index_type!(TemperatureSensor, crate::catalogue::TEMPERATURE_SENSORS);
index_type!(SoftwareSensor, crate::catalogue::SOFTWARE_SENSORS);
index_type!(CurvePoint, crate::catalogue::CURVE_POINTS);
index_type!(LedController, 12);
