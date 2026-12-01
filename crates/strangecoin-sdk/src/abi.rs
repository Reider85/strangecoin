use std::path::Path;

use strangecoin_core::abi::{decode_args, encode_args, AbiDocument, AbiValue};

use crate::error::Result;

#[macro_export]
macro_rules! sc_mutability {
    (view) => {
        strangecoin_core::abi::StateMutability::View
    };
    (pure) => {
        strangecoin_core::abi::StateMutability::Pure
    };
    (nonpayable) => {
        strangecoin_core::abi::StateMutability::Nonpayable
    };
    (payable) => {
        strangecoin_core::abi::StateMutability::Payable
    };
}

#[macro_export]
macro_rules! contract_abi {
    (name = $name:expr; $( fn $function:ident ( $( $param:ident : $type:expr ),* ) -> ( $( $output:expr ),* ) [ $mutability:ident ] ; )*) => {{
        let mut functions: Vec<strangecoin_core::abi::AbiFunction> = Vec::new();
        $(
            let inputs: Vec<strangecoin_core::abi::AbiParam> = vec![
                $( strangecoin_core::abi::AbiParam::new(stringify!($param), $type) ),*
            ];
            let outputs: Vec<strangecoin_core::abi::AbiParam> = vec![
                $( strangecoin_core::abi::AbiParam::new("out", $output) ),*
            ];
            functions.push(strangecoin_core::abi::AbiFunction {
                name: stringify!($function).to_string(),
                inputs,
                outputs,
                state_mutability: $crate::sc_mutability!($mutability),
            });
        )*
        strangecoin_core::abi::AbiDocument::new($name, functions)
    }};
}

pub fn write_json_abi(document: &AbiDocument, path: &Path) -> Result<()> {
    std::fs::write(path, serde_json::to_string_pretty(document)?)?;
    Ok(())
}

pub fn generate_rust_client(document: &AbiDocument) -> String {
    let mut sorted = document.functions.clone();
    sorted.sort_by(|left, right| left.name.cmp(&right.name));
    let abi_json = serde_json::to_string(document).unwrap_or_default();
    let module = snake_case(&document.name);
    let mut out = String::new();
    out.push_str(&format!("pub mod {module} {{\n"));
    out.push_str(
        "    use strangecoin_core::abi::{decode_args, encode_args, AbiDocument, AbiValue};\n\n",
    );
    out.push_str(&format!(
        "    const ABI_JSON: &str = r#\"{abi_json}\"#;\n\n"
    ));
    out.push_str("    pub fn document() -> AbiDocument {\n");
    out.push_str("        serde_json::from_str(ABI_JSON).expect(\"embedded ABI\")\n");
    out.push_str("    }\n\n");
    out.push_str("    pub fn calldata(function: &str, values: &[AbiValue]) -> Vec<u8> {\n");
    out.push_str("        let doc = document();\n");
    out.push_str(
        "        let entry = doc.function_by_name(function).expect(\"known function\");\n",
    );
    out.push_str("        let mut bytes = entry.selector().to_vec();\n");
    out.push_str(
        "        bytes.extend(encode_args(&entry.inputs, values).expect(\"encode args\"));\n",
    );
    out.push_str("        bytes\n");
    out.push_str("    }\n");
    for function in &sorted {
        let name = &function.name;
        out.push_str(&format!("\n    pub fn {name}("));
        for (index, input) in function.inputs.iter().enumerate() {
            if index > 0 {
                out.push_str(", ");
            }
            out.push_str(&format!("{}: AbiValue", snake_case(&input.name)));
        }
        out.push_str(") -> Vec<u8> {\n");
        out.push_str(&format!("        calldata(\"{name}\", &["));
        for (index, input) in function.inputs.iter().enumerate() {
            if index > 0 {
                out.push_str(", ");
            }
            out.push_str(&snake_case(&input.name));
        }
        out.push_str("])\n    }\n");
        out.push_str(&format!(
            "\n    pub fn decode_{name}(data: &[u8]) -> Vec<AbiValue> {{\n"
        ));
        out.push_str("        let doc = document();\n");
        out.push_str(&format!(
            "        let entry = doc.function_by_name(\"{name}\").expect(\"known function\");\n"
        ));
        out.push_str("        decode_args(&entry.outputs, data).expect(\"decode outputs\")\n");
        out.push_str("    }\n");
    }
    out.push_str("}\n");
    out
}

pub fn encode_calldata(
    document: &AbiDocument,
    function: &str,
    values: &[AbiValue],
) -> Result<Vec<u8>> {
    let entry = document.function_by_name(function).ok_or_else(|| {
        crate::error::SdkError::Other(format!("unknown ABI function `{function}`"))
    })?;
    let mut bytes = entry.selector().to_vec();
    bytes.extend(encode_args(&entry.inputs, values)?);
    Ok(bytes)
}

pub fn decode_output(document: &AbiDocument, function: &str, data: &[u8]) -> Result<Vec<AbiValue>> {
    let entry = document.function_by_name(function).ok_or_else(|| {
        crate::error::SdkError::Other(format!("unknown ABI function `{function}`"))
    })?;
    Ok(decode_args(&entry.outputs, data)?)
}

fn snake_case(value: &str) -> String {
    let mut out = String::new();
    let mut previous_underscore = false;
    for ch in value.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            previous_underscore = false;
        } else if !previous_underscore {
            out.push('_');
            previous_underscore = true;
        }
    }
    let trimmed = out.trim_matches('_').to_string();
    if trimmed.chars().next().is_some_and(|ch| ch.is_ascii_digit()) {
        format!("_{trimmed}")
    } else {
        trimmed
    }
}
