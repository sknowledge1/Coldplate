//! The field `unit`, readable for versions that know fewer units.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::Unit;

#[derive(Serialize)]
struct Written {
    unit: Unit,
    #[serde(rename = "newer-unit", skip_serializing_if = "Option::is_none")]
    newer: Option<&'static str>,
}

#[derive(Deserialize)]
struct Read {
    #[serde(default)]
    unit: Unit,
    #[serde(default, rename = "newer-unit")]
    newer: Option<Unit>,
}

pub fn serialize<S: Serializer>(unit: &Unit, serializer: S) -> Result<S::Ok, S::Error> {
    let newer = unit.newer_name();
    Written { unit: *unit, newer }.serialize(serializer)
}

pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Unit, D::Error> {
    let read = Read::deserialize(deserializer)?;
    // An older version changes `unit` alone.
    let newer = read.newer.filter(|_| read.unit == Unit::Rational);
    Ok(newer.unwrap_or(read.unit))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::Graph;
    use crate::{HostSensorInfo, InputValue, VirtualSensor};

    #[test]
    fn every_unit_comes_back_and_older_versions_find_one_they_know() {
        for unit in Unit::ALL {
            let sensor = VirtualSensor {
                id: "v".into(),
                name: "V".into(),
                active: true,
                unit,
                keep: false,
                graph: Graph::empty(),
            };
            let input = InputValue {
                unit,
                ..serde_json::from_str(r#"{"id":"i","name":"I"}"#).unwrap()
            };
            let info = HostSensorInfo {
                id: "h".into(),
                name: "H".into(),
                unit,
                folder: vec![],
            };
            let written = [
                serde_json::to_value(&sensor).unwrap(),
                serde_json::to_value(&input).unwrap(),
                serde_json::to_value(&info).unwrap(),
            ];
            for value in &written {
                match unit.newer_name() {
                    Some(name) => {
                        assert_eq!(value["unit"], "rational");
                        assert_eq!(value["newer-unit"], name);
                    }
                    None => assert!(value.get("newer-unit").is_none()),
                }
            }
            let [a, b, c] = written;
            assert_eq!(serde_json::from_value::<VirtualSensor>(a).unwrap(), sensor);
            assert_eq!(serde_json::from_value::<InputValue>(b).unwrap(), input);
            assert_eq!(serde_json::from_value::<HostSensorInfo>(c).unwrap(), info);
        }
    }

    #[test]
    fn a_unit_chosen_by_an_older_version_wins() {
        let text = r#"{"id":"h","name":"H","unit":"celsius","newer-unit":"terabyte"}"#;
        let info: HostSensorInfo = serde_json::from_str(text).unwrap();
        assert_eq!(info.unit, Unit::Celsius);
    }
}
