(module
  (memory (export "memory") 1)
  (data (i32.const 0) "val!")
  (func (export "main") (result i32)
    (i32.const 42)))
