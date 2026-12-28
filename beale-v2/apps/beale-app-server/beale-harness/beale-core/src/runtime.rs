//! Host runtime configuration shared by serving and command-line operations.
use tokio::runtime::{Builder, Runtime};

// Native async polling still uses the worker's stack. Reserve headroom for
// debug-build provider, review, and Swarm call chains on Windows in particular.
// This is per OS thread, not per agent; Windows commits stack pages on demand.
const WORKER_STACK_BYTES: usize = 8 * 1024 * 1024;

pub(super) fn build() -> std::io::Result<Runtime> {
    Builder::new_multi_thread()
        .thread_stack_size(WORKER_STACK_BYTES)
        .enable_all()
        .build()
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    fn stack_reserve() -> usize {
        let mut low = 0;
        let mut high = 0;
        // SAFETY: both pointers refer to writable, properly aligned locals.
        unsafe {
            windows_sys::Win32::System::Threading::GetCurrentThreadStackLimits(&mut low, &mut high);
        }
        high - low
    }

    #[test]
    fn actual_runtime_workers_and_blocking_threads_have_stack_headroom() {
        let runtime = build().unwrap();
        runtime.block_on(async {
            // block_on itself runs on the caller, so explicitly spawn to sample
            // the workers used by actual session and scheduler tasks.
            assert!(tokio::spawn(async { stack_reserve() }).await.unwrap() >= WORKER_STACK_BYTES);
            assert!(
                tokio::task::spawn_blocking(stack_reserve).await.unwrap() >= WORKER_STACK_BYTES
            );
        });
    }
}
