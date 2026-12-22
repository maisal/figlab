//! Serde also reads named structs from positional arrays. Our JSON schema
//! allows only objects. Ask for a map before calling the derived methods.
//! `remote = "Self"` generates those methods without implementing the traits.

use crate::Operation;
use crate::model::{Axes, Axis, Bottom, Font, Graph, Left, Size, Style, Trace};
use serde::de::{MapAccess, Visitor, value::MapAccessDeserializer};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

macro_rules! object {
    ($ty:ty $(, $validate:path)?) => {
        impl Serialize for $ty {
            fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                <$ty>::serialize(self, s)
            }
        }

        impl<'de> Deserialize<'de> for $ty {
            fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                struct Object;
                impl<'de> Visitor<'de> for Object {
                    type Value = $ty;

                    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                        f.write_str("a JSON object")
                    }

                    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                        <$ty>::deserialize(MapAccessDeserializer::new(map))
                            $(.and_then(|v| $validate(v).map_err(serde::de::Error::custom)))?
                    }
                }
                d.deserialize_map(Object)
            }
        }
    };
}

object!(Size);
object!(Font);
object!(Axis<Bottom>);
object!(Axis<Left>);
object!(Axes, Axes::validate);
object!(Style);
object!(Trace);
object!(Graph, Graph::validate);
object!(Operation);
