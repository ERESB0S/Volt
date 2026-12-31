// Copyright 2026 Eresbos (github.com/ERESB0S)
// SPDX-License-Identifier: GPL-3.0-or-later
//! Klavyeyi diğer USB cihazlarını rahatsız etmeden bulma.
//!
//! `HidApi::new()` ve `refresh_devices()` bilgisayardaki BÜTÜN HID cihazlarını açıp adlarını ve seri numaralarını sorar.
//! Bazı cihazlar buna çok yavaş cevap verir (HyperX QuadCast 2 S: ~1,8 sn) ve bu sırada kendi işlerini geciktirir
//! (mikrofonun dokunmatik sessiz tuşu gibi). Bu yüzden:
//!   - klavyenin takılı olup olmadığına Windows'un cihaz listesinden bakılır (hiçbir cihaz açılmaz),
//!   - tam tarama yalnızca klavye takılıyken ve program boyunca bir kez yapılır; sonrakiler VID/PID ile süzülür.

use anyhow::{Context, Result};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_GET_DEVICE_INTERFACE_LIST_PRESENT, CM_Get_Device_Interface_List_SizeW, CM_Get_Device_Interface_ListW, CR_BUFFER_SMALL, CR_SUCCESS,
};
use windows::core::{GUID, PCWSTR};

const HID_SINIFI: GUID = GUID::from_u128(0x4d1e55b2_f16f_11cf_88cb_001111000030);

/// Takılı HID arayüzlerinin yolları (küçük harf), ör. `\\?\hid#vid_0c45&pid_5104&mi_01#...`
fn yollar() -> Vec<String> {
    // Liste iki çağrı arasında büyüyebilir: birkaç kez dene
    for _ in 0..4 {
        let mut n = 0u32;
        let mut v;
        let c = unsafe {
            if CM_Get_Device_Interface_List_SizeW(&mut n, &HID_SINIFI, PCWSTR::null(), CM_GET_DEVICE_INTERFACE_LIST_PRESENT) != CR_SUCCESS {
                return Vec::new();
            }
            v = vec![0u16; n as usize];
            CM_Get_Device_Interface_ListW(&HID_SINIFI, PCWSTR::null(), &mut v, CM_GET_DEVICE_INTERFACE_LIST_PRESENT)
        };
        if c == CR_SUCCESS {
            return v.split(|&k| k == 0).filter(|y| !y.is_empty()).map(|y| String::from_utf16_lossy(y).to_lowercase()).collect();
        }
        if c != CR_BUFFER_SMALL {
            break;
        }
    }
    Vec::new()
}

fn eslesir(yol: &str, vid: u16, pid: u16, arayuz: Option<u8>) -> bool {
    yol.contains(&format!("vid_{vid:04x}&pid_{pid:04x}")) && arayuz.is_none_or(|a| yol.contains(&format!("&mi_{a:02x}")))
}

/// Cihaz takılı mı? Hiçbir cihazı açmaz, USB trafiği oluşturmaz.
pub fn takili(vid: u16, pid: u16, arayuz: Option<u8>) -> bool {
    yollar().iter().any(|y| eslesir(y, vid, pid, arayuz))
}

/// Takılıysa ve `kosul`a uyan arayüzü varsa cihazı açar; yoksa None.
pub fn ac(vid: u16, pid: u16, kosul: impl Fn(&DeviceInfo) -> bool) -> Result<Option<HidDevice>> {
    static API: Mutex<Option<HidApi>> = Mutex::new(None);
    if !takili(vid, pid, None) {
        return Ok(None);
    }
    let mut kilit = API.lock().unwrap_or_else(|e| e.into_inner());
    if kilit.is_none() {
        *kilit = Some(HidApi::new().context("HID kütüphanesi başlatılamadı")?);
    }
    let api = kilit.as_mut().unwrap();
    let _ = api.reset_devices();
    let _ = api.add_devices(vid, pid);
    match api.device_list().find(|d| d.vendor_id() == vid && d.product_id() == pid && kosul(d)) {
        Some(d) => Ok(Some(d.open_device(api).context("Klavye açılamadı")?)),
        None => Ok(None),
    }
}

#[cfg(test)]
mod testler {
    use super::*;

    #[test]
    fn yol_eslesmesi() {
        let y = r"\\?\hid#vid_0c45&pid_5104&mi_01#8&1&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        assert!(eslesir(y, 0x0C45, 0x5104, None));
        assert!(eslesir(y, 0x0C45, 0x5104, Some(1)));
        assert!(!eslesir(y, 0x0C45, 0x5104, Some(0)));
        assert!(!eslesir(y, 0x0C45, 0x5004, None));
    }

    /// Klavye takılı değilken arama hızlı bitmeli (diğer cihazlara dokunulmuyor)
    #[test]
    fn olmayan_cihaz_hizli() {
        assert!(!yollar().is_empty(), "Windows cihaz listesi okunamadı");
        let t = std::time::Instant::now();
        for _ in 0..20 {
            assert!(ac(0x0C45, 0xFFFE, |_| true).unwrap().is_none());
        }
        println!("20 arama: {:?}", t.elapsed());
        assert!(t.elapsed().as_millis() < 1000);
    }

    /// Bulma ve açma yolunu takılı gerçek bir cihazla dener (cihaza hiçbir şey yazılmaz):
    /// VOLT_DENEME=39ab:9016 cargo test --lib gercek_cihaz -- --ignored --nocapture
    #[test]
    #[ignore = "takılı bir HID cihazı ister (VOLT_DENEME=vid:pid)"]
    fn gercek_cihaz() {
        let d = std::env::var("VOLT_DENEME").expect("VOLT_DENEME=vid:pid");
        let (v, p) = d.split_once(':').unwrap();
        let (v, p) = (u16::from_str_radix(v, 16).unwrap(), u16::from_str_radix(p, 16).unwrap());
        assert!(takili(v, p, None));
        // Klavyedeki gibi satıcıya özel arayüz aranır; bırakılıp yeniden açılabilmeli
        for n in 0..3 {
            let t = std::time::Instant::now();
            let c = ac(v, p, |d| d.usage_page() >= 0xFF00).unwrap().expect("satıcıya özel arayüz bulunamadı");
            let b = c.get_device_info().unwrap();
            assert_eq!((b.vendor_id(), b.product_id()), (v, p));
            println!("{n}. açma: {:?} ({:04x}/{:02x}, arayüz {})", t.elapsed(), b.usage_page(), b.usage(), b.interface_number());
        }
        // Takılı ama aranan arayüzü yok: hata değil, "bulunamadı"
        assert!(ac(v, p, |_| false).unwrap().is_none());
    }
}
