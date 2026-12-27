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
mod notification {
    use std::ffi::{CStr, c_char, c_int};

    const PERCENTAGE: &CStr = c"com.apple.system.powersources.percent";
    const PERCENTAGE_MASK: u64 = 0xff;
    const VALID: u64 = 1 << 19;

    unsafe extern "C" {
        fn notify_register_check(name: *const c_char, token: *mut c_int) -> u32;
        fn notify_get_state(token: c_int, state: *mut u64) -> u32;
    }

    pub fn state() -> Option<u64> {
        let mut token = 0;
        let mut state = 0;
        let is_read = unsafe {
            notify_register_check(PERCENTAGE.as_ptr(), &raw mut token) == 0
                && notify_get_state(token, &raw mut state) == 0
        };
        is_read.then_some(state)
    }

    pub fn is_above(state: u64, threshold: i64) -> bool {
        state & VALID != 0 && (state & PERCENTAGE_MASK) as i64 - 1 > threshold
    }
}

#[cfg(target_os = "macos")]
mod registry {
    use std::ffi::{CStr, c_char, c_int, c_long, c_void};

    const LIBRARY: &CStr = c"/System/Library/Frameworks/IOKit.framework/IOKit";
    const LAZY: c_int = 1;
    const UTF8: u32 = 0x0800_0100;
    const SIGNED_64_BIT: c_long = 4;

    type Reference = *const c_void;

    unsafe extern "C" {
        fn dlopen(path: *const c_char, mode: c_int) -> *mut c_void;
        fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
    }

    pub struct Functions {
        create_string: unsafe extern "C" fn(Reference, *const c_char, u32) -> Reference,
        type_of: unsafe extern "C" fn(Reference) -> usize,
        boolean_type: unsafe extern "C" fn() -> usize,
        boolean_value: unsafe extern "C" fn(Reference) -> u8,
        number_type: unsafe extern "C" fn() -> usize,
        number_value: unsafe extern "C" fn(Reference, c_long, *mut c_void) -> u8,
        release: unsafe extern "C" fn(Reference),
        matching: unsafe extern "C" fn(*const c_char) -> Reference,
        matching_service: unsafe extern "C" fn(u32, Reference) -> u32,
        create_property: unsafe extern "C" fn(u32, Reference, Reference, u32) -> Reference,
        release_object: unsafe extern "C" fn(u32) -> i32,
    }

    pub struct Service {
        id: u32,
        functions: Functions,
    }

    unsafe fn function<T>(library: *mut c_void, name: &CStr) -> Option<T> {
        unsafe {
            let address = dlsym(library, name.as_ptr());
            (!address.is_null()).then(|| std::mem::transmute_copy(&address))
        }
    }

    impl Functions {
        pub fn load() -> Option<Self> {
            unsafe {
                let library = dlopen(LIBRARY.as_ptr(), LAZY);
                if library.is_null() {
                    return None;
                }
                Some(Self {
                    create_string: function(library, c"CFStringCreateWithCString")?,
                    type_of: function(library, c"CFGetTypeID")?,
                    boolean_type: function(library, c"CFBooleanGetTypeID")?,
                    boolean_value: function(library, c"CFBooleanGetValue")?,
                    number_type: function(library, c"CFNumberGetTypeID")?,
                    number_value: function(library, c"CFNumberGetValue")?,
                    release: function(library, c"CFRelease")?,
                    matching: function(library, c"IOServiceMatching")?,
                    matching_service: function(library, c"IOServiceGetMatchingService")?,
                    create_property: function(library, c"IORegistryEntryCreateCFProperty")?,
                    release_object: function(library, c"IOObjectRelease")?,
                })
            }
        }
    }

    impl Service {
        pub fn power_source() -> Option<Self> {
            let functions = Functions::load()?;
            let id = unsafe {
                (functions.matching_service)(0, (functions.matching)(c"IOPMPowerSource".as_ptr()))
            };
            (id != 0).then_some(Self { id, functions })
        }

        fn property<T>(&self, key: &CStr, read: impl Fn(Reference) -> Option<T>) -> Option<T> {
            unsafe {
                let name = (self.functions.create_string)(std::ptr::null(), key.as_ptr(), UTF8);
                if name.is_null() {
                    return None;
                }
                let value = (self.functions.create_property)(self.id, name, std::ptr::null(), 0);
                (self.functions.release)(name);
                if value.is_null() {
                    return None;
                }
                let result = read(value);
                (self.functions.release)(value);
                result
            }
        }

        pub fn boolean(&self, key: &CStr) -> Option<bool> {
            self.property(key, |value| unsafe {
                ((self.functions.type_of)(value) == (self.functions.boolean_type)())
                    .then(|| (self.functions.boolean_value)(value) != 0)
            })
        }

        pub fn integer(&self, key: &CStr) -> Option<i64> {
            self.property(key, |value| {
                let mut number: i64 = 0;
                unsafe {
                    ((self.functions.type_of)(value) == (self.functions.number_type)()
                        && (self.functions.number_value)(
                            value,
                            SIGNED_64_BIT,
                            (&raw mut number).cast(),
                        ) != 0)
                        .then_some(number)
                }
            })
        }
    }

    impl Drop for Service {
        fn drop(&mut self) {
            unsafe { (self.functions.release_object)(self.id) };
        }
    }
}

#[cfg(target_os = "macos")]
pub fn battery_info(threshold: i64) -> Option<BatteryInfo> {
    if notification::state().is_some_and(|state| notification::is_above(state, threshold)) {
        return None;
    }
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
pub fn battery_info(_threshold: i64) -> Option<BatteryInfo> {
    None
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::battery_info;
    use super::notification::{is_above, state};
    use super::registry::Functions;

    #[test]
    fn notified_percentage_is_compared() {
        let valid = 1 << 19;
        for (state, threshold, expected) in [
            (valid | 100, 98, true),
            (valid | 100, 99, false),
            (valid | 100, 100, false),
            (valid | 1, 0, false),
            (valid | 1, -1, true),
            (valid | 1 << 21 | 100, 10, true),
            (valid, 10, false),
            (100, 10, false),
            (0, i64::MIN, false),
            (valid | 100, i64::MAX, false),
        ] {
            assert_eq!(
                is_above(state, threshold),
                expected,
                "{state:#x} {threshold}"
            );
        }
    }

    #[test]
    fn notification_is_read() {
        assert!(state().is_some());
    }

    #[test]
    fn functions_are_loaded() {
        assert!(Functions::load().is_some());
    }

    #[test]
    fn battery_is_read_up_to_the_threshold() {
        assert_eq!(battery_info(-2), None);
        assert!(
            battery_info(100).is_none_or(|info| (0.0..=info.energy_full).contains(&info.energy))
        );
    }
}
