use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::convert::Infallible;
use std::path::{Path, PathBuf};

use crate::handler::RawBytes;
use crate::manifest::{
    CloseBehavior, DisplayInfo, LogLevel, MenuItemConfig, NamedTsType, Theme, ThemePreference,
};

/// Zero-macro TypeScript schema reflection trait used by [`crate::App::command_typed`] and `forge bindings`.
pub trait TsSchema {
    /// Inline TypeScript type expression (for example `"string"`, `"number | null"`, or `"GreetRes"`).
    fn ts_type() -> String;

    /// Whether a struct field of this type can be omitted in JSON (`true` for `Option<T>`).
    fn is_optional() -> bool {
        false
    }

    /// Collects any named `export interface` / `export type` declarations referenced by this type.
    fn register_defs(_defs: &mut BTreeMap<String, String>) {}
}

/// Collects the inline TypeScript type and transitive named definitions for `T`.
pub fn collect_schema<T: TsSchema>(defs: &mut BTreeMap<String, String>) -> String {
    T::register_defs(defs);
    T::ts_type()
}

/// Converts a map of `(name, declaration)` pairs into a sorted [`Vec<NamedTsType>`].
pub(crate) fn defs_to_vec(defs: BTreeMap<String, String>) -> Vec<NamedTsType> {
    defs.into_iter()
        .map(|(name, declaration)| NamedTsType { name, declaration })
        .collect()
}

impl TsSchema for () {
    fn ts_type() -> String {
        "void".to_string()
    }
}

impl TsSchema for Infallible {
    fn ts_type() -> String {
        "never".to_string()
    }
}

impl TsSchema for bool {
    fn ts_type() -> String {
        "boolean".to_string()
    }
}

impl TsSchema for char {
    fn ts_type() -> String {
        "string".to_string()
    }
}

impl TsSchema for String {
    fn ts_type() -> String {
        "string".to_string()
    }
}

impl TsSchema for &str {
    fn ts_type() -> String {
        "string".to_string()
    }
}

impl TsSchema for Cow<'_, str> {
    fn ts_type() -> String {
        "string".to_string()
    }
}

impl TsSchema for PathBuf {
    fn ts_type() -> String {
        "string".to_string()
    }
}

impl TsSchema for &Path {
    fn ts_type() -> String {
        "string".to_string()
    }
}

impl TsSchema for RawBytes {
    fn ts_type() -> String {
        "Uint8Array".to_string()
    }
}

impl TsSchema for serde_json::Value {
    fn ts_type() -> String {
        "unknown".to_string()
    }
}

impl TsSchema for CloseBehavior {
    fn ts_type() -> String {
        "\"close\" | \"hide\" | \"emit\"".to_string()
    }
}

impl TsSchema for LogLevel {
    fn ts_type() -> String {
        "\"trace\" | \"debug\" | \"info\" | \"warn\" | \"error\"".to_string()
    }
}

impl TsSchema for Theme {
    fn ts_type() -> String {
        "\"light\" | \"dark\"".to_string()
    }
}

impl TsSchema for ThemePreference {
    fn ts_type() -> String {
        "\"system\" | \"light\" | \"dark\"".to_string()
    }
}

impl TsSchema for DisplayInfo {
    fn ts_type() -> String {
        "DisplayInfo".to_string()
    }

    fn register_defs(defs: &mut BTreeMap<String, String>) {
        defs.entry("DisplayInfo".to_string()).or_insert_with(|| {
            "export interface DisplayInfo {\n  name?: string | null;\n  x: number;\n  y: number;\n  width: number;\n  height: number;\n  scale_factor: number;\n  is_primary: boolean;\n}".to_string()
        });
    }
}

impl TsSchema for MenuItemConfig {
    fn ts_type() -> String {
        "MenuItemConfig".to_string()
    }

    fn register_defs(defs: &mut BTreeMap<String, String>) {
        defs.entry("MenuItemConfig".to_string()).or_insert_with(|| {
            "export interface MenuItemConfig {\n  id?: string | null;\n  label?: string | null;\n  accelerator?: string | null;\n  separator?: boolean;\n  enabled?: boolean;\n}".to_string()
        });
    }
}

macro_rules! impl_number_ts_schema {
    ($($ty:ty),* $(,)?) => {
        $(
            impl TsSchema for $ty {
                fn ts_type() -> String {
                    "number".to_string()
                }
            }
        )*
    };
}

impl_number_ts_schema!(
    i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, u128, usize, f32, f64
);

impl<T: TsSchema> TsSchema for Option<T> {
    fn ts_type() -> String {
        format!("{} | null", T::ts_type())
    }

    fn is_optional() -> bool {
        true
    }

    fn register_defs(defs: &mut BTreeMap<String, String>) {
        T::register_defs(defs);
    }
}

impl<T: TsSchema> TsSchema for Vec<T> {
    fn ts_type() -> String {
        format!("Array<{}>", T::ts_type())
    }

    fn register_defs(defs: &mut BTreeMap<String, String>) {
        T::register_defs(defs);
    }
}

impl<T: TsSchema, const N: usize> TsSchema for [T; N] {
    fn ts_type() -> String {
        format!("Array<{}>", T::ts_type())
    }

    fn register_defs(defs: &mut BTreeMap<String, String>) {
        T::register_defs(defs);
    }
}

impl<K: TsSchema, V: TsSchema> TsSchema for HashMap<K, V> {
    fn ts_type() -> String {
        format!("Record<{}, {}>", K::ts_type(), V::ts_type())
    }

    fn register_defs(defs: &mut BTreeMap<String, String>) {
        K::register_defs(defs);
        V::register_defs(defs);
    }
}

impl<K: TsSchema, V: TsSchema> TsSchema for BTreeMap<K, V> {
    fn ts_type() -> String {
        format!("Record<{}, {}>", K::ts_type(), V::ts_type())
    }

    fn register_defs(defs: &mut BTreeMap<String, String>) {
        K::register_defs(defs);
        V::register_defs(defs);
    }
}

impl<A: TsSchema, B: TsSchema> TsSchema for (A, B) {
    fn ts_type() -> String {
        format!("[{}, {}]", A::ts_type(), B::ts_type())
    }

    fn register_defs(defs: &mut BTreeMap<String, String>) {
        A::register_defs(defs);
        B::register_defs(defs);
    }
}

/// Zero-proc-macro declarative helper implementing [`TsSchema`] for Rust structs and string-union enums.
///
/// ### Examples
/// ```rust
/// use serde::{Deserialize, Serialize};
///
/// #[derive(Deserialize, Serialize)]
/// struct GreetReq {
///     name: String,
///     title: Option<String>,
/// }
///
/// forge::impl_forge_schema!(struct GreetReq {
///     name: String,
///     title: Option<String>,
/// });
/// ```
#[macro_export]
macro_rules! impl_forge_schema {
    (@push_fields $defs:ident, $lines:ident,) => {};
    (@push_fields $defs:ident, $lines:ident, $field:ident ? : $fty:ty $(, $($rest:tt)* )? ) => {
        <$fty as $crate::TsSchema>::register_defs($defs);
        $lines.push(::std::format!(
            "  {}?: {};",
            ::std::stringify!($field),
            <$fty as $crate::TsSchema>::ts_type()
        ));
        $crate::impl_forge_schema!(@push_fields $defs, $lines, $( $($rest)* )?);
    };
    (@push_fields $defs:ident, $lines:ident, $field:ident : $fty:ty $(, $($rest:tt)* )? ) => {
        <$fty as $crate::TsSchema>::register_defs($defs);
        let opt_mark = if <$fty as $crate::TsSchema>::is_optional() { "?" } else { "" };
        $lines.push(::std::format!(
            "  {}{}: {};",
            ::std::stringify!($field),
            opt_mark,
            <$fty as $crate::TsSchema>::ts_type()
        ));
        $crate::impl_forge_schema!(@push_fields $defs, $lines, $( $($rest)* )?);
    };
    (struct $name:ident { $($body_tokens:tt)* }) => {
        impl $crate::TsSchema for $name {
            fn ts_type() -> ::std::string::String {
                ::std::stringify!($name).to_string()
            }

            fn register_defs(defs: &mut ::std::collections::BTreeMap<::std::string::String, ::std::string::String>) {
                let type_name = ::std::stringify!($name).to_string();
                if defs.contains_key(&type_name) {
                    return;
                }
                // Insert placeholder first to prevent infinite recursion on self-referential types.
                defs.insert(type_name.clone(), ::std::string::String::new());
                #[allow(unused_mut)]
                let mut lines = ::std::vec::Vec::new();
                $crate::impl_forge_schema!(@push_fields defs, lines, $($body_tokens)*);
                let body = if lines.is_empty() {
                    ::std::format!("export interface {} {{}}", type_name)
                } else {
                    ::std::format!("export interface {} {{\n{}\n}}", type_name, lines.join("\n"))
                };
                defs.insert(type_name, body);
            }
        }
    };
    (enum $name:ident { $( $lit:literal ),+ $(,)? }) => {
        impl $crate::TsSchema for $name {
            fn ts_type() -> ::std::string::String {
                ::std::stringify!($name).to_string()
            }

            fn register_defs(defs: &mut ::std::collections::BTreeMap<::std::string::String, ::std::string::String>) {
                let type_name = ::std::stringify!($name).to_string();
                if defs.contains_key(&type_name) {
                    return;
                }
                let variants: ::std::vec::Vec<::std::string::String> = ::std::vec![
                    $( ::std::format!("{:?}", $lit) ),+
                ];
                defs.insert(
                    type_name.clone(),
                    ::std::format!("export type {} = {};", type_name, variants.join(" | ")),
                );
            }
        }
    };
}
