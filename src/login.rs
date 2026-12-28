use anyhow::{Result, anyhow};
use objc2_service_management::{SMAppService, SMAppServiceStatus};

/// macOS owns this setting: the user can also change it in System Settings.
pub fn enabled() -> bool {
    // SAFETY: plain calls on the service object of this app.
    unsafe { SMAppService::mainAppService().status() == SMAppServiceStatus::Enabled }
}

pub fn set(enabled: bool) -> Result<()> {
    // SAFETY: as above; failures come back as errors.
    let result = unsafe {
        let service = SMAppService::mainAppService();
        if enabled {
            service.registerAndReturnError()
        } else {
            service.unregisterAndReturnError()
        }
    };
    result.map_err(|error| anyhow!("start at login: {}", error.localizedDescription()))
}
