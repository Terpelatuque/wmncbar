use windows::Win32::Foundation::BOOL;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    eMultimedia, eRender, IMMDeviceEnumerator, MMDeviceEnumerator,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};

fn get_endpoint_volume() -> Option<IAudioEndpointVolume> {
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let device = enumerator.GetDefaultAudioEndpoint(eRender, eMultimedia).ok()?;
        device.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None).ok()
    }
}

pub fn get_volume_and_mute() -> (f32, bool) {
    let Some(ep) = get_endpoint_volume() else {
        return (0.5, false);
    };
    unsafe {
        let vol = ep.GetMasterVolumeLevelScalar().unwrap_or(0.5).clamp(0.0, 1.0);
        let muted = ep.GetMute().map(|b| b.as_bool()).unwrap_or(false);
        (vol, muted)
    }
}

pub fn set_volume(level: f32) {
    let Some(ep) = get_endpoint_volume() else {
        return;
    };
    unsafe {
        let clamped = level.clamp(0.0, 1.0);
        let _ = ep.SetMasterVolumeLevelScalar(clamped, std::ptr::null());
        if clamped > 0.01 {
            let _ = ep.SetMute(BOOL::from(false), std::ptr::null());
        }
    }
}

pub fn toggle_mute() -> bool {
    let Some(ep) = get_endpoint_volume() else {
        return false;
    };
    unsafe {
        let cur = ep.GetMute().map(|b| b.as_bool()).unwrap_or(false);
        let next = !cur;
        let _ = ep.SetMute(BOOL::from(next), std::ptr::null());
        next
    }
}
