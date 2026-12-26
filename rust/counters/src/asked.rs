use crate::Card;
use std::ffi::c_void;
use windows::Win32::NetworkManagement::IpHelper::{
    FreeMibTable, GetIfTable2, IF_TYPE_ETHERNET_CSMACD, IF_TYPE_IEEE80211, MIB_IF_TABLE2,
};
use windows::Win32::NetworkManagement::Ndis::{IfOperStatusUp, MediaConnectStateConnected};
use windows::Win32::System::Performance::{
    PDH_CSTATUS_NEW_DATA, PDH_CSTATUS_VALID_DATA, PDH_FMT, PDH_FMT_COUNTERVALUE_ITEM_W,
    PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PDH_MORE_DATA, PdhAddEnglishCounterW, PdhCloseQuery,
    PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhOpenQueryW,
};
use windows::core::{HSTRING, PCWSTR};

/// Without this Windows cuts everything at 100, also a processor that is faster than its base speed. The crate has no name for it.
const NO_LIMIT: u32 = 0x8000;

/// Counters that are read together. Each value is about the time between the last two readings.
pub struct Query {
    handle: PDH_HQUERY,
    counters: Vec<Option<PDH_HCOUNTER>>,
}

// SAFETY: a query belongs to no thread, and each use needs `&mut` or the only owner.
unsafe impl Send for Query {}

impl Query {
    /// The names are the English ones, whatever the language of Windows. One it does not know stays without values.
    pub fn open(paths: &[&str]) -> Option<Self> {
        let mut handle = PDH_HQUERY::default();
        // SAFETY: the handle is written before this returns.
        if unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut handle) } != 0 {
            return None;
        }
        let add = |path: &&str| {
            let mut counter = PDH_HCOUNTER::default();
            // SAFETY: the query is open, and the path lives until this returns.
            let status =
                unsafe { PdhAddEnglishCounterW(handle, &HSTRING::from(*path), 0, &mut counter) };
            (status == 0).then_some(counter)
        };
        let counters = paths.iter().map(add).collect();
        Some(Self { handle, counters })
    }

    pub fn read(&mut self) {
        // SAFETY: the query is open. When this fails, the counters say so for each value.
        unsafe { PdhCollectQueryData(self.handle) };
    }

    /// The name and the value of each instance of a counter, by its place in `open`. Those without a value are left out.
    pub fn values(&mut self, place: usize) -> Vec<(String, f64)> {
        let Some(counter) = self.counters.get(place).copied().flatten() else {
            return Vec::new();
        };
        let format = PDH_FMT(PDH_FMT_DOUBLE.0 | NO_LIMIT);
        let (mut bytes, mut count) = (0, 0);
        // SAFETY: without a buffer this only says how large one has to be.
        let status =
            unsafe { PdhGetFormattedCounterArrayW(counter, format, &mut bytes, &mut count, None) };
        if status != PDH_MORE_DATA {
            return Vec::new();
        }
        let size = size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>();
        // The names stand behind the items in the same buffer.
        let mut items =
            vec![PDH_FMT_COUNTERVALUE_ITEM_W::default(); (bytes as usize).div_ceil(size)];
        let buffer = Some(items.as_mut_ptr());
        // SAFETY: the buffer has at least `bytes` bytes and the alignment of an item.
        let status = unsafe {
            PdhGetFormattedCounterArrayW(counter, format, &mut bytes, &mut count, buffer)
        };
        if status != 0 {
            return Vec::new();
        }
        let value = |item: &PDH_FMT_COUNTERVALUE_ITEM_W| {
            let status = item.FmtValue.CStatus;
            let is_good = status == PDH_CSTATUS_VALID_DATA || status == PDH_CSTATUS_NEW_DATA;
            if !is_good || item.szName.is_null() {
                return None;
            }
            // SAFETY: Windows wrote a text with an end into the buffer, and a double as the format asks.
            let (name, value) = unsafe {
                (
                    item.szName.to_string().ok()?,
                    item.FmtValue.Anonymous.doubleValue,
                )
            };
            value.is_finite().then_some((name, value))
        };
        items
            .iter()
            .take(count as usize)
            .filter_map(value)
            .collect()
    }
}

impl Drop for Query {
    fn drop(&mut self) {
        // SAFETY: the query is open, and nothing uses it after this.
        unsafe { PdhCloseQuery(self.handle) };
    }
}

/// The connected Wi-Fi and Ethernet cards, without the ones that programs make. `None` when Windows does not say.
pub fn cards() -> Option<Vec<Card>> {
    let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    // SAFETY: Windows writes a table of its own, which is given back below.
    if unsafe { GetIfTable2(&mut table) }.is_err() || table.is_null() {
        return None;
    }
    // SAFETY: the table has `NumEntries` rows from `Table` on, and lives until `FreeMibTable`.
    let rows = unsafe {
        let count = (*table).NumEntries as usize;
        std::slice::from_raw_parts((&raw const (*table).Table).cast(), count)
    };
    let card = |row: &windows::Win32::NetworkManagement::IpHelper::MIB_IF_ROW2| {
        // The first bit is a real card, the second a filter over one, the third a real plug or antenna.
        let is_real = row.InterfaceAndOperStatusFlags._bitfield & 0b111 == 0b101;
        let is_connected =
            row.OperStatus == IfOperStatusUp && row.MediaConnectState == MediaConnectStateConnected;
        let is_wifi = row.Type == IF_TYPE_IEEE80211;
        let card = Card {
            // SAFETY: both forms of this union are the same 64 bits.
            id: unsafe { row.InterfaceLuid.Value },
            is_wifi,
            received: row.InOctets,
            sent: row.OutOctets,
        };
        let is_known = is_wifi || row.Type == IF_TYPE_ETHERNET_CSMACD;
        (is_real && is_connected && is_known).then_some(card)
    };
    let cards = rows.iter().filter_map(card).collect();
    // SAFETY: nothing uses the table after this.
    unsafe { FreeMibTable(table.cast::<c_void>()) };
    Some(cards)
}
