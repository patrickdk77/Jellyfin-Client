use std::{
    alloc::{self, Layout},
    cell::{Cell, RefCell},
    ptr,
    rc::Rc,
};

use rquickjs::allocator::Allocator;

#[derive(Default)]
pub struct Heap {
    limit: usize,
    pub current: Cell<u32>,
    pub starved: Cell<bool>,
    pub over_share: Cell<bool>,
    pub over_total: Cell<bool>,
    total: Cell<usize>,
    slots: RefCell<Vec<usize>>,
}

impl Heap {
    pub fn new(limit: usize) -> Rc<Self> {
        let limit = limit.min(u32::MAX as usize / 2);
        Rc::new(Self {
            limit,
            slots: RefCell::new(vec![0]),
            ..Self::default()
        })
    }

    pub fn add_slot(&self) -> u32 {
        let mut slots = self.slots.borrow_mut();
        slots.push(0);
        slots.len() as u32 - 1
    }

    pub fn used(&self, slot: u32) -> usize {
        self.slots.borrow()[slot as usize]
    }

    pub fn total(&self) -> usize {
        self.total.get()
    }

    pub fn share(&self) -> usize {
        self.limit / 2
    }

    fn charge(&self, slot: u32, old: usize, new: usize) -> bool {
        let mut slots = self.slots.borrow_mut();
        let used = &mut slots[slot as usize];
        let (own, total) = (
            (*used - old).saturating_add(new),
            (self.total.get() - old).saturating_add(new),
        );
        if new > old {
            let over_share = slot != 0 && own > self.share();
            let over_total = !over_share && total > self.limit;
            if over_share || over_total || self.starved.get() {
                self.over_share.set(self.over_share.get() || over_share);
                self.over_total.set(self.over_total.get() || over_total);
                return false;
            }
        }
        *used = own;
        self.total.set(total);
        true
    }
}

pub struct Meter(pub Rc<Heap>);

const HEADER: usize = 8;

#[repr(C)]
struct Header {
    size: u32,
    slot: u32,
}

fn block_size(size: usize) -> Option<usize> {
    size.checked_next_multiple_of(8)?
        .checked_add(HEADER)
        .filter(|size| u32::try_from(*size).is_ok())
}

impl Meter {
    fn allocate(&self, size: usize, zeroed: bool) -> *mut u8 {
        let slot = self.0.current.get();
        let Some(full) = block_size(size) else {
            self.0.over_share.set(true);
            return ptr::null_mut();
        };
        if !self.0.charge(slot, 0, full) {
            return ptr::null_mut();
        }
        unsafe {
            let layout = Layout::from_size_align_unchecked(full, 8);
            let block = if zeroed {
                alloc::alloc_zeroed(layout)
            } else {
                alloc::alloc(layout)
            };
            if block.is_null() {
                self.0.charge(slot, full, 0);
                return block;
            }
            block.cast::<Header>().write(Header {
                size: full as u32,
                slot,
            });
            block.add(HEADER)
        }
    }
}

unsafe impl Allocator for Meter {
    fn alloc(&mut self, size: usize) -> *mut u8 {
        self.allocate(size, false)
    }

    fn calloc(&mut self, count: usize, size: usize) -> *mut u8 {
        match count.checked_mul(size) {
            None | Some(0) => ptr::null_mut(),
            Some(size) => self.allocate(size, true),
        }
    }

    unsafe fn dealloc(&mut self, ptr: *mut u8) {
        unsafe {
            let block = ptr.sub(HEADER);
            let Header { size, slot } = block.cast::<Header>().read();
            self.0.charge(slot, size as usize, 0);
            alloc::dealloc(block, Layout::from_size_align_unchecked(size as usize, 8));
        }
    }

    unsafe fn realloc(&mut self, ptr: *mut u8, new_size: usize) -> *mut u8 {
        let Some(full) = block_size(new_size) else {
            self.0.over_share.set(true);
            return ptr::null_mut();
        };
        unsafe {
            let block = ptr.sub(HEADER);
            let Header { size, slot } = block.cast::<Header>().read();
            if !self.0.charge(slot, size as usize, full) {
                return ptr::null_mut();
            }
            let moved = alloc::realloc(block, Layout::from_size_align_unchecked(size as usize, 8), full);
            if moved.is_null() {
                self.0.charge(slot, full, size as usize);
                return moved;
            }
            moved.cast::<Header>().write(Header {
                size: full as u32,
                slot,
            });
            moved.add(HEADER)
        }
    }

    unsafe fn usable_size(ptr: *mut u8) -> usize {
        unsafe { ptr.sub(HEADER).cast::<Header>().read().size as usize - HEADER }
    }
}
