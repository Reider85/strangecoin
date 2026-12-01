pub const ABI_JSON: &str = r#"{"format_version":"json-v1","name":"Counter","functions":[{"name":"increment","inputs":[{"name":"by","type":"uint64"}],"outputs":[{"name":"out","type":"uint64"}],"state_mutability":"nonpayable"},{"name":"get","inputs":[],"outputs":[{"name":"out","type":"uint64"}],"state_mutability":"view"}],"events":[],"errors":[]}"#;

pub const WAT: &str = include_str!("../contract.wat");

pub const SELECTOR_INCREMENT: [u8; 4] = [0xd0, 0x66, 0x4d, 0xc7];
pub const SELECTOR_GET: [u8; 4] = [0x1e, 0x92, 0x6a, 0x5b];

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
    fn abi_document_is_well_formed() {
        assert!(abi_json().contains("\"format_version\":\"json-v1\""));
        assert!(abi_json().contains("increment"));
        assert_eq!(SELECTOR_INCREMENT, [0xd0, 0x66, 0x4d, 0xc7]);
        assert!(WAT.contains("(export \"main\")"));
    }
}
