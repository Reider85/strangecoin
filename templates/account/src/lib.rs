pub const ABI_JSON: &str = r#"{"format_version":"json-v1","name":"{{name}}","functions":[{"name":"validateUserOp","inputs":[{"name":"op","type":"bytes"}],"outputs":[{"name":"approved","type":"bool"}],"state_mutability":"view"},{"name":"execute","inputs":[{"name":"target","type":"address"}],"outputs":[],"state_mutability":"nonpayable"}],"events":[],"errors":[]}"#;

pub const WAT: &str = include_str!("../contract.wat");

#[macro_export]
macro_rules! abi {
    () => {
        $crate::ABI_JSON
    };
}

pub fn abi_json() -> &'static str {
    abi!()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_template_is_well_formed() {
        assert!(abi_json().contains("\"format_version\":\"json-v1\""));
        assert!(abi_json().contains("validateUserOp"));
        assert!(WAT.contains("(export \"main\")"));
    }
}
