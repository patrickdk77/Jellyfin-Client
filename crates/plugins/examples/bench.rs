use std::{
    fs, mem,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use jfc_plugins::{Completion, Engine, EngineConfig, Event, Host, HostCommand, HostRequest};
use serde_json::json;

struct Silent;

impl Host for Silent {
    fn request(&self, _: &str, _: HostRequest, _: Completion) {}
    fn command(&self, _: &str, _: HostCommand) {}
}

const CODE: &str = r#"import { ui, on, settings, storage, log } from "jellyfin";
on("ready", () => log("ready"));
on("navigate", ({ route }: { route: string }) => storage.set("route", route));
ui.menuItem({ where: "item", title: "Test", onClick: (item: any) => ui.toast(item.Name) });
ui.homeSection({ id: "test", title: "Test", render: async () => <div class="row"><b>Hi</b></div> });
"#;

#[cfg(windows)]
fn private_bytes() -> usize {
    use windows_sys::Win32::System::{
        ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX},
        Threading::GetCurrentProcess,
    };
    unsafe {
        let mut memory: PROCESS_MEMORY_COUNTERS_EX = mem::zeroed();
        let size = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        GetProcessMemoryInfo(
            GetCurrentProcess(),
            (&raw mut memory).cast::<PROCESS_MEMORY_COUNTERS>(),
            size,
        );
        memory.PrivateUsage
    }
}

#[cfg(windows)]
fn cpu_time() -> (Duration, u64) {
    use windows_sys::Win32::{
        Foundation::FILETIME,
        System::Threading::{GetCurrentProcess, GetProcessTimes},
        System::WindowsProgramming::QueryProcessCycleTime,
    };
    unsafe {
        let mut times: [FILETIME; 4] = mem::zeroed();
        let [created, exited, kernel, user] = &mut times;
        GetProcessTimes(GetCurrentProcess(), created, exited, kernel, user);
        let mut cycles = 0;
        QueryProcessCycleTime(GetCurrentProcess(), &mut cycles);
        let ticks = |time: &FILETIME| u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime);
        (Duration::from_nanos((ticks(kernel) + ticks(user)) * 100), cycles)
    }
}

#[cfg(windows)]
fn main() {
    let dir = tempfile::tempdir().unwrap();
    let plugins = dir.path().join("plugins");
    for index in 0..20 {
        let id = format!("p{index}");
        let folder = plugins.join(&id);
        fs::create_dir_all(&folder).unwrap();
        let manifest = json!({ "id": id, "name": id, "version": "1.0.0", "main": "index.tsx", "permissions": ["ui"] });
        fs::write(folder.join("manifest.json"), manifest.to_string()).unwrap();
        fs::write(
            folder.join("index.tsx"),
            format!("{CODE}\nexport const id = {index};\n"),
        )
        .unwrap();
    }

    for pass in ["cold transpile cache", "warm transpile cache"] {
        let config = EngineConfig {
            cache_dir: Some(dir.path().join("cache")),
            ..EngineConfig::default()
        };
        let base = private_bytes();
        let engine = Engine::new(Arc::new(Silent), config);
        engine.scan(&plugins);
        let loaded = |count: usize| {
            let stats = engine.stats();
            stats.plugins.len() == count && stats.plugins.values().all(|plugin| plugin.calls > 0)
        };
        println!("{pass}");
        let started = Instant::now();
        engine.enable("p0").unwrap();
        println!("  enable() returned after {:?}", started.elapsed());
        while !loaded(1) {
            thread::yield_now();
        }
        println!("  1 plugin running after {:?}", started.elapsed());
        thread::sleep(Duration::from_millis(300));
        println!(
            "  1 plugin: {} KiB private memory, {} KiB JS heap",
            private_bytes().saturating_sub(base) / 1024,
            engine.stats().heap_bytes / 1024
        );
        let started = Instant::now();
        for index in 1..20 {
            engine.enable(&format!("p{index}")).unwrap();
        }
        while !loaded(20) {
            thread::yield_now();
        }
        println!("  19 more running after {:?}", started.elapsed());
        engine.drain();
        thread::sleep(Duration::from_millis(300));
        println!(
            "  20 plugins: {} KiB private memory, {} KiB JS heap",
            private_bytes().saturating_sub(base) / 1024,
            engine.stats().heap_bytes / 1024
        );

        if pass.starts_with("warm") {
            let (cpu, cycles) = cpu_time();
            thread::sleep(Duration::from_secs(10));
            let (cpu_after, cycles_after) = cpu_time();
            println!(
                "  10 idle seconds: {:?} CPU time, {} CPU cycles",
                cpu_after - cpu,
                cycles_after - cycles
            );
            let (cpu, cycles) = cpu_time();
            for position in 0..600 {
                engine.post(Event::PlaybackProgress {
                    position_ms: position * 16,
                    duration_ms: 1,
                    paused: false,
                });
                thread::sleep(Duration::from_millis(16));
            }
            let (cpu_after, cycles_after) = cpu_time();
            println!(
                "  600 unheard position posts: {:?} CPU time, {} CPU cycles",
                cpu_after - cpu,
                cycles_after - cycles
            );
        }
    }
}

#[cfg(not(windows))]
fn main() {
    println!("This benchmark only reads process counters on Windows");
}
