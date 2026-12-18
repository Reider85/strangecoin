;; Minimal AA account contract (S5-core-P05 / ADR-0041 template).
;; Self-dispatch via `main`; extend this body with session-key scope checks
;; (height TTL) or guardian-threshold recovery before production use.
(module
  (import "sc" "input_read" (func $input_read (param i32 i32) (result i32)))
  (memory (export "memory") 1)
  (func (export "main") (result i32)
    (drop (call $input_read (i32.const 0) (i32.const 64)))
    (if (i32.lt_u (i32.load (i32.const 0)) (i32.const 1)) (then (unreachable)))
    (i32.const 1)))
