use std::io::Write;
use std::time::Instant;

use wasmtime::{Config, Engine, Instance, Module, OptLevel, Store, StoreLimitsBuilder, Trap};

use crate::{Error, MAX_TEXT, Mode, Result};

const MEMORY: usize = 4 << 20;
const FUEL: u64 = 5_000_000;

fn engine() -> Result<Engine> {
    let mut config = Config::new();
    config
        .consume_fuel(true)
        .max_wasm_stack(256 << 10)
        .wasm_memory64(false)
        .wasm_multi_memory(false)
        .memory_reservation(MEMORY as u64)
        .memory_guard_size(65_536)
        .memory_init_cow(false)
        .wasm_relaxed_simd(false)
        .wasm_simd(false)
        .cranelift_nan_canonicalization(true)
        .cranelift_opt_level(OptLevel::None);
    Engine::new(&config).map_err(|_| Error::Engine)
}

// Don't expose guest-controlled module names or engine diagnostics to the host.
fn trap(err: wasmtime::Error) -> Error {
    match err.downcast_ref::<Trap>() {
        Some(Trap::OutOfFuel) => Error::Fuel,
        _ => Error::Trap,
    }
}

enum Output<'guest> {
    Integer(i64),
    Text(&'guest str),
}

pub(super) fn execute(
    mode: Mode,
    bytes: &[u8],
    input: &[u8],
    deadline: Instant,
    output: &mut impl Write,
) -> Result<()> {
    let engine = engine()?;
    // Only core Wasm binaries; never deserialize native code or link any host API.
    let module = Module::from_binary(&engine, bytes).map_err(|_| Error::Module)?;
    if module.imports().next().is_some() {
        return Err(Error::Imports);
    }
    let limits = StoreLimitsBuilder::new()
        .instances(1)
        .memories(1)
        .memory_size(MEMORY)
        .tables(1)
        .table_elements(4096)
        .trap_on_grow_failure(true)
        .build();
    let mut store = Store::new(&engine, limits);
    store.limiter(|limits| limits);
    // Instantiation can execute a start function; it shares the call's budget.
    store.set_fuel(FUEL).map_err(|_| Error::Engine)?;
    let guest = Instance::new(&mut store, &module, &[]).map_err(trap)?;
    let memory = guest.get_memory(&mut store, "memory").ok_or(Error::Abi)?;
    if memory.data_size(&store) < MAX_TEXT {
        return Err(Error::Abi);
    }
    memory.write(&mut store, 0, input).map_err(|_| Error::Abi)?;
    let length = input.len() as i32;
    let result = match mode {
        Mode::Task => {
            let task = guest
                .get_typed_func::<i32, i64>(&mut store, "bay_task_v1")
                .map_err(|_| Error::Abi)?;
            Output::Integer(task.call(&mut store, length).map_err(trap)?)
        }
        Mode::Transform => {
            let transform = guest
                .get_typed_func::<i32, i32>(&mut store, "bay_transform_v1")
                .map_err(|_| Error::Abi)?;
            let size = transform.call(&mut store, length).map_err(trap)? as usize;
            if size > MAX_TEXT {
                return Err(Error::Output);
            }
            let bytes = &memory.data(&store)[..size];
            Output::Text(str::from_utf8(bytes).map_err(|_| Error::Output)?)
        }
    };
    if Instant::now() >= deadline {
        return Err(Error::Timeout);
    }
    match result {
        Output::Integer(value) => write!(output, "{value}")?,
        Output::Text(text) => output.write_all(text.as_bytes())?,
    }
    Ok(())
}
