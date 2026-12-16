//! A flag read from the environment, the command line or development.

/// A flag's value: flags are booleans and numbers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FlagValue {
    Boolean(bool),
    /// `parseInt`'s answer: a whole number, as a JavaScript number.
    Number(f64),
}

impl FlagValue {
    /// JavaScript's truthiness (`toBeTruthy`).
    pub fn truthy(self) -> bool {
        match self {
            FlagValue::Boolean(b) => b,
            FlagValue::Number(n) => n != 0.0 && !n.is_nan(),
        }
    }
}

pub struct FlagBuilder {
    /// In the order the flags were added: the built object's key order.
    flags: Vec<(String, FlagValue)>,
    overrides: Vec<(String, String)>,
    argv: Vec<String>,
}

impl FlagBuilder {
    /// `argv` is `process.argv`: the executable first.
    pub fn new(argv: Vec<String>) -> Self {
        Self { flags: Vec::new(), overrides: Vec::new(), argv }
    }

    fn set(&mut self, name: &str, value: FlagValue) {
        match self.flags.iter_mut().find(|(k, _)| k == name) {
            Some(entry) => entry.1 = value,
            None => self.flags.push((name.to_string(), value)),
        }
    }

    pub fn add_boolean_flag(mut self, name: &str, value: Option<&str>, default_value: bool) -> Self {
        self.set(name, FlagValue::Boolean(parse_boolean_flag(value, default_value)));
        self
    }

    pub fn add_integer_flag(mut self, name: &str, value: Option<&str>, default_value: f64) -> Self {
        self.set(name, FlagValue::Number(parse_integer_flag(value, default_value)));
        self
    }

    pub fn with_override(mut self, flag_to_override: &str, flag_name: &str) -> Self {
        match self.overrides.iter_mut().find(|(k, _)| k == flag_name) {
            Some(entry) => entry.1 = flag_to_override.to_string(),
            None => self.overrides.push((flag_name.to_string(), flag_to_override.to_string())),
        }
        self
    }

    /// The flags, each with its name, in the order they were added.
    pub fn build(self) -> Vec<(String, FlagValue)> {
        let overrides = self.handle_flag_overrides();
        let mut flags = self.flags;
        for (name, value) in overrides {
            match flags.iter_mut().find(|(k, _)| *k == name) {
                Some(entry) => entry.1 = value,
                None => flags.push((name, value)),
            }
        }
        flags
    }

    fn handle_flag_overrides(&self) -> Vec<(String, FlagValue)> {
        let mut flag_overrides: Vec<(String, FlagValue)> = Vec::new();
        let mut put = |name: &str, value: FlagValue| match flag_overrides.iter_mut().find(|(k, _)| k == name) {
            Some(entry) => entry.1 = value,
            None => flag_overrides.push((name.to_string(), value)),
        };
        for argument in self.argv.iter().skip(1) {
            // const [key, value] = argument.split("=");
            let mut pieces = argument.split('=');
            let key = pieces.next().unwrap_or("");
            let value = pieces.next().filter(|v| !v.is_empty());
            let Some((_, flag_to_override)) = self.overrides.iter().find(|(k, _)| k == key) else { continue };
            if flag_to_override.is_empty() {
                continue;
            }
            let Some((_, current_flag_value)) = self.flags.iter().find(|(k, _)| k == flag_to_override) else { continue };
            match *current_flag_value {
                FlagValue::Number(current) => {
                    if let Some(value) = value {
                        put(flag_to_override, FlagValue::Number(parse_integer_flag(Some(value), current)));
                    }
                }
                FlagValue::Boolean(current) => match value {
                    // This allows us to handle something like --some-boolean-flag=false
                    Some(value) => put(flag_to_override, FlagValue::Boolean(parse_boolean_flag(Some(value), current))),
                    None => put(flag_to_override, FlagValue::Boolean(true)),
                },
            }
        }
        flag_overrides
    }
}

pub(crate) fn parse_boolean_flag(value: Option<&str>, default_value: bool) -> bool {
    let Some(value) = value.filter(|v| !v.is_empty()) else {
        return default_value;
    };
    let lower = value.to_lowercase();
    !(value == "0" || lower == "false" || lower == "undefined" || lower == "null")
}

pub(crate) fn parse_integer_flag(value: Option<&str>, default_value: f64) -> f64 {
    let Some(value) = value else {
        return default_value;
    };
    let parsed_number = crate::js::parse_int(value);
    if !parsed_number.is_finite() {
        default_value
    } else {
        parsed_number
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENABLE_FOO: &str = "ENABLE_FOO";
    const SOME_NUMBER_FIELD: &str = "SOME_NUMBER_FIELD";

    struct Flags {
        enable_foo: FlagValue,
        some_number_field: FlagValue,
    }

    fn get_flags_from_mock_process(variables: &[(&str, &str)], args: &[&str]) -> Flags {
        let env = |name: &str| variables.iter().find(|(k, _)| *k == name).map(|(_, v)| *v);
        let mut argv = vec!["current_executable".to_string()];
        argv.extend(args.iter().map(|a| a.to_string()));

        let flags = FlagBuilder::new(argv)
            .add_boolean_flag("enableFoo", env(ENABLE_FOO), false)
            .with_override("enableFoo", "--enable-foo")
            .add_integer_flag("someNumberField", env(SOME_NUMBER_FIELD), 0.0)
            .with_override("someNumberField", "--some-number-field")
            .build();
        assert_eq!(flags.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), ["enableFoo", "someNumberField"]);
        Flags { enable_foo: flags[0].1, some_number_field: flags[1].1 }
    }

    #[test]
    fn overrides_build_flags_with_runtime_flags() {
        let flags = get_flags_from_mock_process(&[(ENABLE_FOO, "0")], &["--enable-foo"]);
        assert!(flags.enable_foo.truthy());
    }

    #[test]
    fn sets_boolean_runtime_flags() {
        let flags = get_flags_from_mock_process(&[(ENABLE_FOO, "1")], &["--enable-foo=false"]);
        assert!(!flags.enable_foo.truthy());
    }

    #[test]
    fn returns_default_flags() {
        let flags = get_flags_from_mock_process(&[(ENABLE_FOO, "")], &[]);
        assert!(!flags.enable_foo.truthy());
    }

    #[test]
    fn parses_true_strings_as_true() {
        let flags = get_flags_from_mock_process(&[(ENABLE_FOO, "true")], &[]);
        assert!(flags.enable_foo.truthy());
    }

    #[test]
    fn parses_1_as_true() {
        let flags = get_flags_from_mock_process(&[(ENABLE_FOO, "1")], &[]);
        assert!(flags.enable_foo.truthy());
    }

    #[test]
    fn parses_undefined_strings_as_false() {
        let flags = get_flags_from_mock_process(&[(ENABLE_FOO, "UNDEFINED")], &[]);
        assert!(!flags.enable_foo.truthy());
    }

    #[test]
    fn parses_false_strings_as_false() {
        let flags = get_flags_from_mock_process(&[(ENABLE_FOO, "FALSE")], &[]);
        assert!(!flags.enable_foo.truthy());
    }

    #[test]
    fn parses_0_as_false() {
        let flags = get_flags_from_mock_process(&[(ENABLE_FOO, "0")], &[]);
        assert!(!flags.enable_foo.truthy());
    }

    #[test]
    fn parses_valid_arguments() {
        let flags = get_flags_from_mock_process(&[], &["--foo-bar-baz", "--enable-foo", "sdfsf", "", "--enable-foo"]);
        assert!(flags.enable_foo.truthy());
    }

    #[test]
    fn parses_build_time_number_flags() {
        let flags = get_flags_from_mock_process(&[(SOME_NUMBER_FIELD, "10")], &[]);
        assert_eq!(flags.some_number_field, FlagValue::Number(10.0));
    }

    #[test]
    fn parses_runtime_number_flags() {
        let flags = get_flags_from_mock_process(&[], &["--some-number-field=123"]);
        assert_eq!(flags.some_number_field, FlagValue::Number(123.0));
    }

    #[test]
    fn ignores_empty_runtime_number_flags() {
        let default_flags = get_flags_from_mock_process(&[], &["--some-number-field="]);
        assert_eq!(default_flags.some_number_field, FlagValue::Number(0.0));
        let config_flags = get_flags_from_mock_process(&[(SOME_NUMBER_FIELD, "123")], &["--some-number-field="]);
        assert_eq!(config_flags.some_number_field, FlagValue::Number(123.0));
    }

    #[test]
    fn overrides_build_time_number_flags() {
        let flags = get_flags_from_mock_process(&[(SOME_NUMBER_FIELD, "10")], &["--some-number-field=456"]);
        assert_eq!(flags.some_number_field, FlagValue::Number(456.0));
    }

    #[test]
    fn handles_negative_numbers() {
        let flags = get_flags_from_mock_process(&[], &["--some-number-field=-123"]);
        assert_eq!(flags.some_number_field, FlagValue::Number(-123.0));
    }
}
