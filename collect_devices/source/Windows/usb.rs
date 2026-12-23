#![expect(unsafe_code, reason = "Windows offers these reads as C functions")]

use std::collections::BTreeMap;
use std::ffi::c_void;
use std::mem::{offset_of, size_of};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::time::Duration;

use coldplate_proto::devices::USB_VENDOR_ID;
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_DRP_ADDRESS, CM_GET_DEVICE_INTERFACE_LIST_PRESENT, CM_Get_Child,
    CM_Get_DevNode_Registry_PropertyW, CM_Get_Device_IDW, CM_Get_Device_Interface_List_SizeW,
    CM_Get_Device_Interface_ListW, CM_Get_Device_Interface_PropertyW, CM_Get_Parent,
    CM_Get_Sibling, CM_LOCATE_DEVNODE_NORMAL, CM_Locate_DevNodeW, CM_Open_DevNode_Key,
    CM_REGISTRY_HARDWARE, CONFIGRET, CR_SUCCESS, RegDisposition_OpenExisting,
};
use windows::Win32::Devices::HumanInterfaceDevice::{
    GUID_DEVINTERFACE_HID, HIDP_CAPS, HIDP_REPORT_TYPE, HIDP_STATUS_SUCCESS, HIDP_VALUE_CAPS,
    HidD_FreePreparsedData, HidD_GetPreparsedData, HidP_Feature, HidP_GetCaps, HidP_GetValueCaps,
    HidP_Input, HidP_Output, PHIDP_PREPARSED_DATA,
};
use windows::Win32::Devices::Properties::{DEVPKEY_Device_InstanceId, DEVPROPTYPE};
use windows::Win32::Devices::Usb::{
    GUID_DEVINTERFACE_USB_HUB, IOCTL_USB_GET_DESCRIPTOR_FROM_NODE_CONNECTION,
    USB_DESCRIPTOR_REQUEST,
};
use windows::Win32::Foundation::{
    ERROR_DEVICE_NOT_CONNECTED, ERROR_IO_PENDING, ERROR_OPERATION_ABORTED, GENERIC_READ, HANDLE,
    WAIT_OBJECT_0,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_OVERLAPPED, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ,
    FILE_SHARE_WRITE, OPEN_EXISTING, ReadFile,
};
use windows::Win32::System::IO::{CancelIoEx, DeviceIoControl, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Registry::{
    HKEY, KEY_READ, RRF_RT_REG_MULTI_SZ, RegCloseKey, RegGetValueW,
};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::core::{GUID, HRESULT, PCWSTR, w};

use crate::rebuild::{Item, lengths};
use crate::record::{Fault, Kind};

const GET_FEATURE: u32 = 0x000b_0192;
const HEAD: usize = offset_of!(USB_DESCRIPTOR_REQUEST, Data);

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn split(buffer: &[u16]) -> Vec<String> {
    buffer
        .split(|&c| c == 0)
        .filter(|part| !part.is_empty())
        .map(String::from_utf16_lossy)
        .collect()
}

fn done(result: CONFIGRET) -> Option<()> {
    (result == CR_SUCCESS).then_some(())
}

fn interfaces(class: &GUID, id: Option<&str>) -> Vec<String> {
    let id = id.map(wide);
    let id = id.as_ref().map_or(PCWSTR::null(), |id| PCWSTR(id.as_ptr()));
    let mut size = 0;
    // SAFETY: `size`, `class` and the terminated `id` outlive the call.
    let sized = unsafe {
        CM_Get_Device_Interface_List_SizeW(
            &mut size,
            class,
            id,
            CM_GET_DEVICE_INTERFACE_LIST_PRESENT,
        )
    };
    let mut buffer = vec![0u16; size as usize];
    // SAFETY: the binding passes the length of `buffer`; `class` and `id` outlive the call.
    let listed = unsafe {
        CM_Get_Device_Interface_ListW(class, id, &mut buffer, CM_GET_DEVICE_INTERFACE_LIST_PRESENT)
    };
    if done(sized).and(done(listed)).is_some() {
        split(&buffer)
    } else {
        vec![]
    }
}

fn node_of(path: &str) -> Option<u32> {
    let path = wide(path);
    let mut kind = DEVPROPTYPE::default();
    let mut id = [0u16; 201];
    let mut size = size_of_val(&id) as u32;
    // SAFETY: `size` gives the length of `id` in bytes; every pointer outlives the call.
    done(unsafe {
        CM_Get_Device_Interface_PropertyW(
            PCWSTR(path.as_ptr()),
            &DEVPKEY_Device_InstanceId,
            &mut kind,
            Some(id.as_mut_ptr().cast()),
            &mut size,
            0,
        )
    })?;
    let mut node = 0;
    // SAFETY: `node` and the terminated `id` outlive the call.
    done(unsafe { CM_Locate_DevNodeW(&mut node, PCWSTR(id.as_ptr()), CM_LOCATE_DEVNODE_NORMAL) })?;
    Some(node)
}

fn parent(node: u32) -> Option<u32> {
    let mut parent = 0;
    // SAFETY: `parent` outlives the call.
    done(unsafe { CM_Get_Parent(&mut parent, node, 0) })?;
    Some(parent)
}

fn children(node: u32) -> Vec<u32> {
    let mut next = 0;
    // SAFETY: `next` outlives the call.
    let mut result = unsafe { CM_Get_Child(&mut next, node, 0) };
    let mut found = vec![];
    while done(result).is_some() {
        found.push(next);
        let last = next;
        // SAFETY: `next` outlives the call.
        result = unsafe { CM_Get_Sibling(&mut next, last, 0) };
    }
    found
}

fn id_of(node: u32) -> Option<String> {
    let mut buffer = [0u16; 201];
    // SAFETY: the binding passes the length of `buffer`.
    done(unsafe { CM_Get_Device_IDW(node, &mut buffer, 0) })?;
    split(&buffer).into_iter().next()
}

fn port_of(node: u32) -> Option<u32> {
    let mut port = 0u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: `size` gives the length of `port`, and both outlive the call.
    done(unsafe {
        CM_Get_DevNode_Registry_PropertyW(
            node,
            CM_DRP_ADDRESS,
            None,
            Some((&raw mut port).cast()),
            &mut size,
            0,
        )
    })?;
    Some(port)
}

fn interface_guid(node: u32) -> Option<String> {
    let mut key = HKEY::default();
    // SAFETY: `key` outlives the call. An existing key is opened for reading only.
    done(unsafe {
        CM_Open_DevNode_Key(
            node,
            KEY_READ.0,
            0,
            RegDisposition_OpenExisting,
            &mut key,
            CM_REGISTRY_HARDWARE,
        )
    })?;
    let mut buffer = [0u16; 256];
    let mut size = size_of_val(&buffer) as u32;
    // SAFETY: `size` gives the length of `buffer` in bytes, and `key` is open.
    let read = unsafe {
        RegGetValueW(
            key,
            PCWSTR::null(),
            w!("DeviceInterfaceGUIDs"),
            RRF_RT_REG_MULTI_SZ,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    // SAFETY: `key` came from CM_Open_DevNode_Key and is not used again.
    let _ = unsafe { RegCloseKey(key) };
    read.ok().ok()?;
    split(&buffer).into_iter().next()
}

fn number(id: &str, mark: &str, len: usize) -> Option<u16> {
    let rest = id.get(id.find(mark)? + mark.len()..)?;
    u16::from_str_radix(rest.get(..len)?, 16).ok()
}

fn interface_of(id: &str) -> Option<u8> {
    number(id, "&MI_", 2).and_then(|number| u8::try_from(number).ok())
}

fn open(path: &str, access: u32, flags: FILE_FLAGS_AND_ATTRIBUTES) -> Option<OwnedHandle> {
    let path = wide(path);
    // SAFETY: the terminated `path` outlives the call.
    let handle = unsafe {
        CreateFileW(
            PCWSTR(path.as_ptr()),
            access,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            flags,
            None,
        )
    }
    .ok()?;
    // SAFETY: CreateFileW returned this open handle, and nothing else owns it.
    Some(unsafe { OwnedHandle::from_raw_handle(handle.0) })
}

fn raw(handle: &OwnedHandle) -> HANDLE {
    HANDLE(handle.as_raw_handle())
}

#[derive(Clone, Copy)]
enum Request {
    Descriptor,
    Feature,
}

fn request(handle: &OwnedHandle, what: Request, data: &mut [u8]) -> windows::core::Result<usize> {
    let code = match what {
        Request::Descriptor => IOCTL_USB_GET_DESCRIPTOR_FROM_NODE_CONNECTION,
        Request::Feature => GET_FEATURE,
    };
    let mut got = 0;
    let size = data.len() as u32;
    let data: *mut c_void = data.as_mut_ptr().cast();
    // SAFETY: `data` is valid for `size` bytes, as input and as output.
    unsafe {
        DeviceIoControl(
            raw(handle),
            code,
            Some(data),
            size,
            Some(data),
            size,
            Some(&mut got),
            None,
        )
    }?;
    Ok(got as usize)
}

pub(crate) struct Unit {
    pub key: String,
    pub product: u16,
    pub collections: Vec<Collection>,
    device: Option<u32>,
}

pub(crate) struct Collection {
    pub interface: u8,
    pub table: Option<Table>,
    path: String,
}

pub(crate) fn connected() -> Vec<Unit> {
    let ours = format!("VID_{USB_VENDOR_ID:04X}&PID_");
    let mut units: Vec<Unit> = vec![];
    for path in interfaces(&GUID_DEVINTERFACE_HID, None) {
        let upper = path.to_ascii_uppercase();
        let Some(product) = number(&upper, &ours, 4) else {
            continue;
        };
        let device = std::iter::successors(node_of(&path), |&node| parent(node)).find(|&node| {
            id_of(node).is_some_and(|id| {
                let id = id.to_ascii_uppercase();
                id.starts_with("USB\\") && id.contains(&ours) && interface_of(&id).is_none()
            })
        });
        let key = device.and_then(id_of).unwrap_or_else(|| path.clone());
        let collection = Collection {
            interface: interface_of(&upper).unwrap_or(0),
            table: Table::read(&path),
            path,
        };
        if let Some(unit) = units.iter_mut().find(|unit| unit.key == key) {
            unit.collections.push(collection);
        } else {
            units.push(Unit {
                key,
                product,
                collections: vec![collection],
                device,
            });
        }
    }
    units
}

impl Unit {
    pub fn guids(&self) -> Vec<(u8, String)> {
        let parts = self.device.map(children).unwrap_or_default();
        parts
            .into_iter()
            .filter_map(|part| {
                let id = id_of(part)?.to_ascii_uppercase();
                Some((interface_of(&id)?, interface_guid(part)?))
            })
            .collect()
    }
}

pub(crate) struct Hub {
    handle: OwnedHandle,
    port: u32,
}

impl Hub {
    pub fn of(unit: &Unit) -> Option<Self> {
        let device = unit.device?;
        let hub = id_of(parent(device)?)?;
        let path = interfaces(&GUID_DEVINTERFACE_USB_HUB, Some(&hub));
        Some(Self {
            handle: open(path.first()?, 0, FILE_FLAGS_AND_ATTRIBUTES(0))?,
            port: port_of(device)?,
        })
    }

    pub fn descriptor(&self, kind: u8, index: u8, language: u16, length: u16) -> Option<Vec<u8>> {
        let mut data = vec![0u8; HEAD + usize::from(length)];
        data[..4].copy_from_slice(&self.port.to_le_bytes());
        data[4..6].copy_from_slice(&[0x80, 6]);
        data[6..8].copy_from_slice(&[index, kind]);
        data[8..10].copy_from_slice(&language.to_le_bytes());
        data[10..12].copy_from_slice(&length.to_le_bytes());
        let got = request(&self.handle, Request::Descriptor, &mut data).ok()?;
        data.truncate(got);
        let answer = data.split_off(HEAD.min(got));
        (answer.len() >= 2 && answer[1] == kind).then_some(answer)
    }
}

pub(crate) struct Table {
    pub page: u16,
    pub usage: u16,
    pub items: Vec<Item>,
    longest_input: usize,
    longest_feature: usize,
}

struct Parsed(PHIDP_PREPARSED_DATA);

impl Drop for Parsed {
    fn drop(&mut self) {
        // SAFETY: HidD_GetPreparsedData made this data, and it is freed once.
        unsafe { HidD_FreePreparsedData(self.0) };
    }
}

impl Parsed {
    fn items(&self, kind: Kind, what: HIDP_REPORT_TYPE, count: u16) -> Vec<Item> {
        let mut caps = vec![HIDP_VALUE_CAPS::default(); usize::from(count)];
        let mut count = count;
        if count == 0 {
            return vec![];
        }
        // SAFETY: `count` gives the length of `caps`, and the parsed data is still held.
        let status = unsafe { HidP_GetValueCaps(what, caps.as_mut_ptr(), &mut count, self.0) };
        if status != HIDP_STATUS_SUCCESS {
            return vec![];
        }
        caps.truncate(usize::from(count));
        caps.iter()
            .map(|caps| Item {
                kind,
                id: caps.ReportID,
                // SAFETY: both forms of the union start with one usage.
                usage: unsafe { caps.Anonymous.NotRange.Usage },
                low: caps.LogicalMin,
                high: caps.LogicalMax,
                bits: caps.BitSize,
                count: caps.ReportCount,
                flags: caps.BitField,
            })
            .collect()
    }
}

fn fault(error: &windows::core::Error) -> Fault {
    if error.code() == HRESULT::from_win32(ERROR_DEVICE_NOT_CONNECTED.0) {
        Fault::Gone
    } else {
        Fault::Other(error.to_string())
    }
}

impl Table {
    fn read(path: &str) -> Option<Self> {
        let handle = open(path, 0, FILE_FLAGS_AND_ATTRIBUTES(0))?;
        let mut parsed = PHIDP_PREPARSED_DATA::default();
        // SAFETY: the handle is open and `parsed` outlives the call.
        if !unsafe { HidD_GetPreparsedData(raw(&handle), &mut parsed) } {
            return None;
        }
        let parsed = Parsed(parsed);
        let mut caps = HIDP_CAPS::default();
        // SAFETY: the parsed data is held and `caps` outlives the call.
        if unsafe { HidP_GetCaps(parsed.0, &mut caps) } != HIDP_STATUS_SUCCESS {
            return None;
        }
        let items = [
            (Kind::Input, HidP_Input, caps.NumberInputValueCaps),
            (Kind::Output, HidP_Output, caps.NumberOutputValueCaps),
            (Kind::Feature, HidP_Feature, caps.NumberFeatureValueCaps),
        ]
        .into_iter()
        .flat_map(|(kind, what, count)| parsed.items(kind, what, count))
        .collect();
        Some(Self {
            page: caps.UsagePage,
            usage: caps.Usage,
            items,
            longest_input: usize::from(caps.InputReportByteLength),
            longest_feature: usize::from(caps.FeatureReportByteLength),
        })
    }
}

pub(crate) struct Hid {
    path: String,
    control: OwnedHandle,
    listen: Option<OwnedHandle>,
    event: OwnedHandle,
    inputs: BTreeMap<u8, usize>,
    longest_input: usize,
    longest_feature: usize,
}

impl Hid {
    pub fn open(collection: &Collection) -> Option<Self> {
        let table = collection.table.as_ref()?;
        // SAFETY: no pointer is passed. The event starts unset and resets by hand.
        let event = unsafe { CreateEventW(None, true, false, PCWSTR::null()) }.ok()?;
        Some(Self {
            control: open(
                &collection.path,
                GENERIC_READ.0,
                FILE_FLAGS_AND_ATTRIBUTES(0),
            )?,
            path: collection.path.clone(),
            listen: None,
            // SAFETY: CreateEventW returned this open handle, and nothing else owns it.
            event: unsafe { OwnedHandle::from_raw_handle(event.0) },
            inputs: lengths(&table.items)
                .into_iter()
                .filter_map(|((kind, id), length)| (kind == Kind::Input).then_some((id, length)))
                .collect(),
            longest_input: table.longest_input,
            longest_feature: table.longest_feature,
        })
    }

    pub fn feature(&self, id: u8) -> Result<Vec<u8>, Fault> {
        let mut data = vec![0u8; self.longest_feature.max(1)];
        data[0] = id;
        let got = request(&self.control, Request::Feature, &mut data).map_err(|e| fault(&e))?;
        data.truncate(got);
        Ok(data)
    }

    pub fn input(&mut self, wait: Duration) -> Result<Option<Vec<u8>>, Fault> {
        if self.listen.is_none() {
            self.listen = open(&self.path, GENERIC_READ.0, FILE_FLAG_OVERLAPPED);
        }
        let listen = raw(self.listen.as_ref().ok_or(Fault::Gone)?);
        let mut data = vec![0u8; self.longest_input];
        let mut state = OVERLAPPED {
            hEvent: raw(&self.event),
            ..Default::default()
        };
        let state = &raw mut state;
        // SAFETY: `data` and `state` stay in place until the read has ended below.
        if let Err(error) = unsafe { ReadFile(listen, Some(&mut data), None, Some(state)) } {
            if error.code() != HRESULT::from_win32(ERROR_IO_PENDING.0) {
                return Err(fault(&error));
            }
            let wait = u32::try_from(wait.as_millis()).unwrap_or(1000);
            // SAFETY: the event handle is open.
            if unsafe { WaitForSingleObject(raw(&self.event), wait) } != WAIT_OBJECT_0 {
                // SAFETY: `state` belongs to this read. The next call waits for its end.
                let _ = unsafe { CancelIoEx(listen, Some(state)) };
            }
        }
        let mut got = 0;
        // SAFETY: `state` belongs to this read. This returns only after the read has ended.
        match unsafe { GetOverlappedResult(listen, state, &mut got, true) } {
            Ok(()) => {
                data.truncate(got as usize);
                if let Some(&length) = data.first().and_then(|id| self.inputs.get(id)) {
                    data.truncate(length);
                }
                Ok((!data.is_empty()).then_some(data))
            }
            Err(e) if e.code() == HRESULT::from_win32(ERROR_OPERATION_ABORTED.0) => Ok(None),
            Err(error) => Err(fault(&error)),
        }
    }
}
