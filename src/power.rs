#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BatteryInfo {
    pub energy: f32,
    pub energy_full: f32,
    pub state: State,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Unknown,
    Charging,
    Discharging,
    Empty,
    Full,
    Paused,
}

#[cfg(target_os = "macos")]
mod registry {
    use std::ffi::{CStr, c_char, c_long, c_void};

    const UTF8: u32 = 0x0800_0100;
    const SIGNED_64_BIT: c_long = 4;

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFStringCreateWithCString(
            allocator: *const c_void,
            text: *const c_char,
            encoding: u32,
        ) -> *const c_void;
        fn CFGetTypeID(value: *const c_void) -> usize;
        safe fn CFBooleanGetTypeID() -> usize;
        fn CFBooleanGetValue(value: *const c_void) -> u8;
        safe fn CFNumberGetTypeID() -> usize;
        fn CFNumberGetValue(value: *const c_void, kind: c_long, number: *mut c_void) -> u8;
        fn CFRelease(value: *const c_void);
    }

    #[link(name = "IOKit", kind = "framework")]
    unsafe extern "C" {
        fn IOServiceMatching(name: *const c_char) -> *const c_void;
        fn IOServiceGetMatchingService(port: u32, matching: *const c_void) -> u32;
        fn IORegistryEntryCreateCFProperty(
            entry: u32,
            key: *const c_void,
            allocator: *const c_void,
            options: u32,
        ) -> *const c_void;
        safe fn IOObjectRelease(object: u32) -> i32;
    }

    pub struct Service(u32);

    impl Service {
        pub fn power_source() -> Option<Self> {
            let service = unsafe {
                IOServiceGetMatchingService(0, IOServiceMatching(c"IOPMPowerSource".as_ptr()))
            };
            (service != 0).then_some(Self(service))
        }

        fn property<T>(&self, key: &CStr, read: impl Fn(*const c_void) -> Option<T>) -> Option<T> {
            unsafe {
                let name = CFStringCreateWithCString(std::ptr::null(), key.as_ptr(), UTF8);
                if name.is_null() {
                    return None;
                }
                let value = IORegistryEntryCreateCFProperty(self.0, name, std::ptr::null(), 0);
                CFRelease(name);
                if value.is_null() {
                    return None;
                }
                let result = read(value);
                CFRelease(value);
                result
            }
        }

        pub fn boolean(&self, key: &CStr) -> Option<bool> {
            self.property(key, |value| unsafe {
                (CFGetTypeID(value) == CFBooleanGetTypeID()).then(|| CFBooleanGetValue(value) != 0)
            })
        }

        pub fn integer(&self, key: &CStr) -> Option<i64> {
            self.property(key, |value| {
                let mut number: i64 = 0;
                unsafe {
                    (CFGetTypeID(value) == CFNumberGetTypeID()
                        && CFNumberGetValue(value, SIGNED_64_BIT, (&raw mut number).cast()) != 0)
                        .then_some(number)
                }
            })
        }
    }

    impl Drop for Service {
        fn drop(&mut self) {
            IOObjectRelease(self.0);
        }
    }
}

#[cfg(target_os = "macos")]
pub fn battery_info() -> Option<BatteryInfo> {
    let service = registry::Service::power_source()?;
    let is_connected = service.boolean(c"ExternalConnected")?;
    let is_charging = service.boolean(c"IsCharging")?;
    let is_full = service.boolean(c"FullyCharged")?;
    let current = service.integer(c"CurrentCapacity")?;
    let maximum = service.integer(c"MaxCapacity")?;
    let amperage = service.integer(c"Amperage")?;
    let voltage = service.integer(c"Voltage")?;
    let capacity = service.integer(c"AppleRawMaxCapacity").unwrap_or(maximum);
    let energy_full = capacity as f32 * 3.6 * (voltage as f32 * 0.001);
    Some(BatteryInfo {
        energy: (current as f32 / maximum as f32).clamp(0.0, 1.0) * energy_full,
        energy_full,
        state: if !is_connected {
            State::Discharging
        } else if is_charging {
            State::Charging
        } else if current == 0 {
            State::Empty
        } else if is_full {
            State::Full
        } else if amperage == 0 {
            State::Paused
        } else {
            State::Unknown
        },
    })
}

#[cfg(not(target_os = "macos"))]
pub fn battery_info() -> Option<BatteryInfo> {
    None
}
