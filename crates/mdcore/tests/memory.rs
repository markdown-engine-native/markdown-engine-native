//! How much memory one engine keeps (counting allocator): for hosts that keep one engine per
//! chat reply. Run: cargo test --release -p markdown-engine-native --test memory -- --nocapture

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicIsize, Ordering};

struct Counting;
static LIVE: AtomicIsize = AtomicIsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        LIVE.fetch_add(l.size() as isize, Ordering::Relaxed);
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        LIVE.fetch_sub(l.size() as isize, Ordering::Relaxed);
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, new: usize) -> *mut u8 {
        LIVE.fetch_add(new as isize - l.size() as isize, Ordering::Relaxed);
        unsafe { System.realloc(p, l, new) }
    }
}

#[global_allocator]
static A: Counting = Counting;

const REPLY: &str = "## 结论\n\n二叉树的**前序遍历**先访问根，再左子树、右子树。复杂度 $O(n)$，空间 $O(h)$。\n\n\
1. 递归写法最直观\n2. 迭代写法用栈，见下面代码\n   - 注意先压右孩子\n\n\
```python\ndef preorder(root):\n    stack, out = [root], []\n    while stack:\n        node = stack.pop()\n        out.append(node.val)\n    return out\n```\n\n\
| 遍历 | 顺序 |\n|---|---|\n| 前序 | 根左右 |\n| 中序 | 左根右 |\n\n\
$$\\sum_{i=1}^{n} i = \\frac{n(n+1)}{2}$$\n\n参考 [[树的基本概念]] 和 https://en.wikipedia.org/wiki/Tree_traversal 。\n";

fn kib(b: isize) -> f64 {
    b as f64 / 1024.0
}

#[test]
fn one_engine_per_reply() {
    // The first engine pays for the process-wide font scan; measure the ones after it.
    let mut warm = mdcore::Engine::new(false, 14.0);
    warm.set_text(REPLY.into());
    warm.layout(560.0);

    let n = 50;
    let base = LIVE.load(Ordering::Relaxed);
    let mut engines = Vec::new();
    for _ in 0..n {
        let mut e = mdcore::Engine::new(false, 14.0);
        e.set_text(REPLY.into());
        e.layout(560.0);
        e.paint(0.0, 1e6);
        engines.push(e);
    }
    let laid = LIVE.load(Ordering::Relaxed) - base;
    for e in &mut engines {
        e.purge_caches();
    }
    let purged = LIVE.load(Ordering::Relaxed) - base;
    println!(
        "per engine with a {}-byte reply: {:.0} KiB laid out and painted, {:.0} KiB after purge_caches",
        REPLY.len(),
        kib(laid / n),
        kib(purged / n)
    );
    // Laid out again after a purge: same picture.
    engines[0].layout(560.0);
    assert!(engines[0].doc_height() > 100.0);
    assert!(purged < laid / 2, "purging frees most of it");
}
