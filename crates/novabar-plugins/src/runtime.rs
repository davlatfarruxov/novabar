//! The sandbox. A plugin is a WebAssembly module run by the `wasmi`
//! interpreter with:
//!
//! * **no imports** — the host provides no functions at all, so a plugin
//!   cannot touch files, sockets, processes, the clock or the UI. Modules that
//!   import anything (WASI included) are rejected at load time.
//! * a **fuel** budget per call (instruction count), so an endless loop traps
//!   instead of hanging the runtime thread;
//! * a **memory** cap per instance;
//! * size caps on the module, on every message and every reply.
//!
//! ABI (all JSON is UTF-8):
//! * export `memory`
//! * export `nb_alloc(len: i32) -> i32` — buffer for the host to write a message into
//! * export `nb_call(ptr: i32, len: i32) -> i64` — handle one message; returns
//!   `(reply_ptr << 32) | reply_len`.

use std::sync::OnceLock;

use wasmi::{Config, Engine, Instance, Linker, Memory, Module, Store, StoreLimits, StoreLimitsBuilder, TypedFunc};

pub const MAX_MODULE_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_MEMORY_BYTES: usize = 64 * 1024 * 1024;
pub const MAX_MESSAGE_BYTES: usize = 256 * 1024;
pub const MAX_REPLY_BYTES: usize = 256 * 1024;
/// Instructions per call; generous for JSON handling, small enough that a
/// runaway loop traps within a fraction of a second.
pub const FUEL_PER_CALL: u64 = 50_000_000;

#[derive(Debug, thiserror::Error, PartialEq, Eq, Clone)]
pub enum SandboxError {
    #[error("module is larger than {} MB", MAX_MODULE_BYTES / 1024 / 1024)]
    TooLarge,
    #[error("invalid WebAssembly: {0}")]
    Invalid(String),
    #[error("plugins may not import host functions (found `{0}`)")]
    Imports(String),
    #[error("missing export `{0}`")]
    MissingExport(&'static str),
    #[error("plugin crashed: {0}")]
    Trap(String),
    #[error("plugin used its whole time budget")]
    OutOfFuel,
    #[error("message too large")]
    MessageTooLarge,
    #[error("invalid reply: {0}")]
    BadReply(String),
}

fn engine() -> &'static Engine {
    static ENGINE: OnceLock<Engine> = OnceLock::new();
    ENGINE.get_or_init(|| {
        let mut c = Config::default();
        c.consume_fuel(true);
        Engine::new(&c)
    })
}

/// A validated, compiled plugin module (cheap to clone).
#[derive(Clone)]
pub struct PluginModule {
    module: Module,
}

impl PluginModule {
    pub fn compile(bytes: &[u8]) -> Result<Self, SandboxError> {
        if bytes.len() > MAX_MODULE_BYTES {
            return Err(SandboxError::TooLarge);
        }
        let module = Module::new(engine(), bytes).map_err(|e| SandboxError::Invalid(e.to_string()))?;
        if let Some(i) = module.imports().next() {
            return Err(SandboxError::Imports(format!("{}::{}", i.module(), i.name())));
        }
        let this = Self { module };
        // Instantiate once now so a broken module fails at load, not on first use.
        this.instantiate()?;
        Ok(this)
    }

    pub fn instantiate(&self) -> Result<Sandbox, SandboxError> {
        let limits = StoreLimitsBuilder::new()
            .memory_size(MAX_MEMORY_BYTES)
            .memories(1)
            .instances(1)
            .tables(4)
            .table_elements(100_000)
            .trap_on_grow_failure(true)
            .build();
        let mut store = Store::new(engine(), limits);
        store.limiter(|l: &mut StoreLimits| l);
        store.set_fuel(FUEL_PER_CALL).map_err(|e| SandboxError::Invalid(e.to_string()))?;
        let linker = Linker::<StoreLimits>::new(engine());
        let instance: Instance = linker.instantiate_and_start(&mut store, &self.module).map_err(trap)?;
        let memory = instance.get_memory(&store, "memory").ok_or(SandboxError::MissingExport("memory"))?;
        let alloc = instance
            .get_typed_func::<i32, i32>(&store, "nb_alloc")
            .map_err(|_| SandboxError::MissingExport("nb_alloc"))?;
        let call = instance
            .get_typed_func::<(i32, i32), i64>(&store, "nb_call")
            .map_err(|_| SandboxError::MissingExport("nb_call"))?;
        Ok(Sandbox { store, memory, alloc, call })
    }
}

fn trap(e: wasmi::Error) -> SandboxError {
    let s = e.to_string();
    if s.contains("fuel") {
        SandboxError::OutOfFuel
    } else {
        SandboxError::Trap(s.chars().take(200).collect())
    }
}

/// One live plugin instance (one per widget instance).
pub struct Sandbox {
    store: Store<StoreLimits>,
    memory: Memory,
    alloc: TypedFunc<i32, i32>,
    call: TypedFunc<(i32, i32), i64>,
}

impl Sandbox {
    /// Send one JSON message and return the JSON reply.
    pub fn call(&mut self, message: &serde_json::Value) -> Result<serde_json::Value, SandboxError> {
        let bytes = serde_json::to_vec(message).map_err(|e| SandboxError::BadReply(e.to_string()))?;
        if bytes.len() > MAX_MESSAGE_BYTES {
            return Err(SandboxError::MessageTooLarge);
        }
        self.store.set_fuel(FUEL_PER_CALL).map_err(|e| SandboxError::Trap(e.to_string()))?;
        let ptr = self.alloc.call(&mut self.store, bytes.len() as i32).map_err(trap)?;
        self.memory
            .write(&mut self.store, ptr as u32 as usize, &bytes)
            .map_err(|_| SandboxError::BadReply("nb_alloc returned an invalid buffer".into()))?;
        let packed = self.call.call(&mut self.store, (ptr, bytes.len() as i32)).map_err(trap)? as u64;
        let (rptr, rlen) = ((packed >> 32) as usize, (packed & 0xffff_ffff) as usize);
        if rlen > MAX_REPLY_BYTES {
            return Err(SandboxError::BadReply("reply too large".into()));
        }
        let mut out = vec![0u8; rlen];
        self.memory
            .read(&self.store, rptr, &mut out)
            .map_err(|_| SandboxError::BadReply("reply outside memory".into()))?;
        serde_json::from_slice(&out).map_err(|e| SandboxError::BadReply(e.to_string()))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A tiny plugin in WAT that echoes its message back.
    pub const ECHO: &str = r#"(module
        (memory (export "memory") 1)
        (global $next (mut i32) (i32.const 1024))
        (func (export "nb_alloc") (param $n i32) (result i32)
            (local $p i32) (local.set $p (global.get $next))
            (global.set $next (i32.add (global.get $next) (local.get $n)))
            (local.get $p))
        (func (export "nb_call") (param $p i32) (param $n i32) (result i64)
            (i64.or (i64.shl (i64.extend_i32_u (local.get $p)) (i64.const 32)) (i64.extend_i32_u (local.get $n)))))"#;

    pub fn module(wat_src: &str) -> Result<PluginModule, SandboxError> {
        PluginModule::compile(&wat::parse_str(wat_src).unwrap())
    }

    #[test]
    fn echo_roundtrip() {
        let mut s = module(ECHO).unwrap().instantiate().unwrap();
        let msg = serde_json::json!({"event": "update", "n": 1});
        assert_eq!(s.call(&msg).unwrap(), msg);
    }

    #[test]
    fn imports_are_refused() {
        let wasi = r#"(module (import "wasi_snapshot_preview1" "fd_write" (func (param i32 i32 i32 i32) (result i32)))
            (memory (export "memory") 1))"#;
        assert_eq!(module(wasi).err(), Some(SandboxError::Imports("wasi_snapshot_preview1::fd_write".into())));
    }

    #[test]
    fn endless_loop_runs_out_of_fuel() {
        let spin = ECHO.replace(
            r#"(func (export "nb_call") (param $p i32) (param $n i32) (result i64)"#,
            r#"(func (export "nb_call") (param $p i32) (param $n i32) (result i64) (loop $l (br $l))"#,
        );
        let mut s = module(&spin).unwrap().instantiate().unwrap();
        let t = std::time::Instant::now();
        assert_eq!(s.call(&serde_json::json!({})), Err(SandboxError::OutOfFuel));
        assert!(t.elapsed() < std::time::Duration::from_secs(5));
        // The budget is per call: a later call gets fuel again (and traps again).
        assert_eq!(s.call(&serde_json::json!({})), Err(SandboxError::OutOfFuel));
    }

    #[test]
    fn memory_is_capped() {
        let greedy = r#"(module (memory (export "memory") 1)
            (func (export "nb_alloc") (param i32) (result i32) (i32.const 0))
            (func (export "nb_call") (param i32 i32) (result i64)
                (drop (memory.grow (i32.const 2000))) (i64.const 0)))"#;
        let mut s = module(greedy).unwrap().instantiate().unwrap();
        assert!(matches!(s.call(&serde_json::json!({})), Err(SandboxError::Trap(_))), "growing past 64 MB traps");
        let huge_initial = r#"(module (memory (export "memory") 2000))"#;
        assert!(module(huge_initial).is_err());
    }

    #[test]
    fn hostile_replies_are_contained() {
        let wild = r#"(module (memory (export "memory") 1)
            (func (export "nb_alloc") (param i32) (result i32) (i32.const 0))
            (func (export "nb_call") (param i32 i32) (result i64) (i64.const 0x7fff000000000010)))"#;
        let mut s = module(wild).unwrap().instantiate().unwrap();
        assert!(matches!(s.call(&serde_json::json!({})), Err(SandboxError::BadReply(_))));
        assert_eq!(module("(module)").err(), Some(SandboxError::MissingExport("memory")));
        assert!(PluginModule::compile(b"not wasm").is_err());
    }
}
