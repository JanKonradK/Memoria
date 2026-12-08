//! A string-keyed record that iterates in JavaScript property order.

use std::fmt;
use std::marker::PhantomData;

use indexmap::IndexMap;
use serde::de::{MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::js::array_index;

/// A `Record<string, V>` as a JS object holds it: array-index keys (`"0"`,
/// `"42"`) first in ascending order, then every other key in insertion order.
///
/// `Object.keys`, `Object.values` and `JSON.stringify` all follow that order,
/// so domain code that iterates a record (for example to find the newest
/// achievement clock) sees entries in the same order on both sides.
#[derive(Clone, PartialEq, Eq)]
pub struct JsMap<V>(IndexMap<String, V>);

impl<V> JsMap<V> {
    pub fn new() -> Self {
        Self(IndexMap::new())
    }

    /// `record[key] = value`: an existing key keeps its place. `__proto__` is
    /// not an own property of a plain object, so it is ignored, as zod does.
    pub fn insert(&mut self, key: impl Into<String>, value: V) -> Option<V> {
        let key = key.into();
        if key == "__proto__" {
            return None;
        }
        if let Some(slot) = self.0.get_mut(&key) {
            return Some(std::mem::replace(slot, value));
        }
        match array_index(&key) {
            Some(index) => {
                let at = self
                    .0
                    .keys()
                    .take_while(|k| array_index(k).is_some_and(|other| other < index))
                    .count();
                self.0.shift_insert(at, key, value);
            }
            None => {
                self.0.insert(key, value);
            }
        }
        None
    }

    /// `delete record[key]`: the other keys keep their order.
    pub fn remove(&mut self, key: &str) -> Option<V> {
        self.0.shift_remove(key)
    }

    pub fn get(&self, key: &str) -> Option<&V> {
        self.0.get(key)
    }

    pub fn get_mut(&mut self, key: &str) -> Option<&mut V> {
        self.0.get_mut(key)
    }

    pub fn contains_key(&self, key: &str) -> bool {
        self.0.contains_key(key)
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn iter(&self) -> indexmap::map::Iter<'_, String, V> {
        self.0.iter()
    }

    pub fn keys(&self) -> indexmap::map::Keys<'_, String, V> {
        self.0.keys()
    }

    pub fn values(&self) -> indexmap::map::Values<'_, String, V> {
        self.0.values()
    }

    pub fn values_mut(&mut self) -> indexmap::map::ValuesMut<'_, String, V> {
        self.0.values_mut()
    }
}

impl<V> Default for JsMap<V> {
    fn default() -> Self {
        Self::new()
    }
}

impl<V: fmt::Debug> fmt::Debug for JsMap<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_map().entries(self.iter()).finish()
    }
}

impl<K: Into<String>, V> FromIterator<(K, V)> for JsMap<V> {
    fn from_iter<I: IntoIterator<Item = (K, V)>>(entries: I) -> Self {
        let mut map = Self::new();
        for (key, value) in entries {
            map.insert(key, value);
        }
        map
    }
}

impl<'a, V> IntoIterator for &'a JsMap<V> {
    type Item = (&'a String, &'a V);
    type IntoIter = indexmap::map::Iter<'a, String, V>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<V: Serialize> Serialize for JsMap<V> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_map(self.iter())
    }
}

impl<'de, V: Deserialize<'de>> Deserialize<'de> for JsMap<V> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct JsMapVisitor<V>(PhantomData<V>);
        impl<'de, V: Deserialize<'de>> Visitor<'de> for JsMapVisitor<V> {
            type Value = JsMap<V>;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a record")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut access: A) -> Result<Self::Value, A::Error> {
                let mut map = JsMap::new();
                while let Some((key, value)) = access.next_entry::<String, V>()? {
                    map.insert(key, value);
                }
                Ok(map)
            }
        }
        deserializer.deserialize_map(JsMapVisitor(PhantomData))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_javascript_property_order() {
        let mut map: JsMap<u8> = [("b", 1), ("10", 2), ("a", 3), ("2", 4), ("01", 5)]
            .into_iter()
            .collect();
        map.insert("b", 9);
        map.insert("__proto__", 7);
        assert_eq!(map.keys().collect::<Vec<_>>(), ["2", "10", "b", "a", "01"]);
        assert_eq!(map.get("b"), Some(&9));
        map.remove("10");
        assert_eq!(map.keys().collect::<Vec<_>>(), ["2", "b", "a", "01"]);
    }

    #[test]
    fn deserializes_into_javascript_order() {
        let map: JsMap<u8> = serde_json::from_str(r#"{"z":1,"9":2,"__proto__":3,"1":4,"z":5}"#).unwrap();
        assert_eq!(
            map.iter().collect::<Vec<_>>(),
            [(&"1".into(), &4), (&"9".into(), &2), (&"z".into(), &5)]
        );
    }
}
