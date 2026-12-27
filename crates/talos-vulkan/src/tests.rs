use std::ptr;

use wgpu::{AdapterInfo, Backend, DeviceType};

use super::*;
use crate::gpu::{AdapterPolicy, Gpu};

mod oracle;

type Entry = unsafe extern "C" fn(*const u8, *mut u8, u32, u32, u32, u32, u32, u32) -> c_int;
const ENTRY: Entry = talos_ugrid_vulkan_v1;
const POINT: Block = Block {
    len: 12,
    width: 12,
    kind: 0,
    big_endian: 0,
    points: 1,
    decode: 0,
};

#[test]
fn rejects_invalid_requests_before_using_a_device() {
    let input = [0; 36];
    let mut output = [0xa5; 36];
    for (len, width, kind, endian, decode) in [
        (0, 12, 0, 0, 0),
        (MAX_LEN + 4, 4, 2, 0, 0),
        (13, 12, 0, 0, 0),
        (12, 0, 0, 0, 0),
        (12, 4, 0, 0, 0),
        (12, 12, 2, 0, 0),
        (12, 12, 3, 0, 0),
        (12, 12, 0, 2, 0),
        (12, 12, 0, 0, 2),
    ] {
        assert_eq!(
            unsafe {
                ENTRY(
                    input.as_ptr(),
                    output.as_mut_ptr(),
                    len,
                    width,
                    kind,
                    endian,
                    1,
                    decode,
                )
            },
            BAD_ARGUMENT
        );
    }
    let raw = output.as_mut_ptr();
    for (src, dst) in [
        (ptr::null(), raw),
        (input.as_ptr(), ptr::null_mut()),
        (raw.cast_const(), raw),
        (raw.cast_const(), raw.wrapping_add(11)),
    ] {
        assert_eq!(unsafe { ENTRY(src, dst, 12, 12, 0, 0, 1, 0) }, BAD_ARGUMENT);
    }
    assert_eq!(output, [0xa5; 36]);
    assert!(GPU.get().is_none());
}

#[test]
fn missing_device_and_unwind_leave_output_untouched() {
    let input = [0; 12];
    let mut output = [0xa5; 12];
    assert_eq!(
        unsafe { run(input.as_ptr(), output.as_mut_ptr(), POINT, || None) },
        UNAVAILABLE
    );
    assert_eq!(
        unsafe {
            run(input.as_ptr(), output.as_mut_ptr(), POINT, || {
                panic!("test panic")
            })
        },
        INTERNAL
    );
    assert_eq!(output, [0xa5; 12]);
}

#[test]
fn hardware_policy_rejects_software_virtual_and_other_backends() {
    let mut adapter = AdapterInfo {
        name: "llvmpipe".into(),
        vendor: 0,
        device: 0,
        device_type: DeviceType::Cpu,
        driver: "llvmpipe".into(),
        driver_info: String::new(),
        backend: Backend::Vulkan,
    };
    assert!(AdapterPolicy::Lavapipe.allows(&adapter));
    for ty in [DeviceType::Cpu, DeviceType::VirtualGpu, DeviceType::Other] {
        adapter.device_type = ty;
        assert!(!AdapterPolicy::Hardware.allows(&adapter));
    }
    for ty in [DeviceType::IntegratedGpu, DeviceType::DiscreteGpu] {
        adapter.device_type = ty;
        adapter.backend = Backend::Vulkan;
        assert!(AdapterPolicy::Hardware.allows(&adapter));
        adapter.backend = Backend::Gl;
        assert!(!AdapterPolicy::Hardware.allows(&adapter));
    }
}

fn software() -> &'static Mutex<Gpu> {
    static SOFTWARE: OnceLock<Mutex<Gpu>> = OnceLock::new();
    SOFTWARE.get_or_init(|| {
        Mutex::new(
            Gpu::open(AdapterPolicy::Lavapipe).expect("Mesa lavapipe Vulkan device required"),
        )
    })
}

fn call_software(input: &[u8], request: Block) -> (c_int, Vec<u8>) {
    let mut input_storage = Vec::with_capacity(input.len() + 1);
    input_storage.push(0x5a);
    input_storage.extend_from_slice(input);
    let mut output = vec![0xa5; input.len() + 2];
    let status = unsafe {
        run(
            input_storage.as_ptr().add(1),
            output.as_mut_ptr().add(1),
            request,
            || Some(software()),
        )
    };
    assert_eq!(output[0], 0xa5);
    assert_eq!(output.pop(), Some(0xa5));
    (status, output.split_off(1))
}

fn fixture(request: &Block) -> Vec<u8> {
    (0..request.len / 4)
        .flat_map(|index| {
            let bits = index
                .wrapping_mul(0xa587_e3b9)
                .rotate_left(index % 32)
                .wrapping_sub(1);
            let word = if request.kind == 1 {
                match index % 17 {
                    0 => request.points,
                    1 => 1,
                    _ => 1 + bits % request.points,
                }
            } else {
                bits
            };
            if request.big_endian == 1 {
                word.to_be_bytes()
            } else {
                word.to_le_bytes()
            }
        })
        .collect()
}

fn parity(kind: u32, width: u32, rows: u32, big_endian: u32) {
    let request = Block {
        len: width * rows,
        width,
        kind,
        big_endian,
        points: 1_000_003,
        decode: 0,
    };
    let raw = fixture(&request);
    let expected = oracle::transform(&request, &raw).unwrap();
    let label = format!("kind={kind} width={width} rows={rows} big_endian={big_endian}");
    let (status, encoded) = call_software(&raw, Block { ..request });
    assert_eq!(status, OK, "{label}");
    assert!(encoded == expected, "encode differs from CPU: {label}");

    let decode = Block {
        decode: 1,
        ..request
    };
    let expected_raw = oracle::transform(&decode, &expected).unwrap();
    let (status, decoded) = call_software(&expected, decode);
    assert_eq!(status, OK, "{label}");
    assert!(decoded == expected_raw, "decode differs from CPU: {label}");
    assert!(decoded == raw, "round trip differs from input: {label}");
}

#[test]
#[ignore = "requires Mesa lavapipe"]
fn lavapipe_matches_original_cpu_transforms_concurrently() {
    std::thread::scope(|scope| {
        for (kind, width) in [
            (0, 12),
            (0, 24),
            (1, 12),
            (1, 16),
            (1, 20),
            (1, 24),
            (1, 32),
            (2, 4),
        ] {
            scope.spawn(move || {
                for endian in [0, 1] {
                    for rows in [1, 3, 255, 256, 257, 513, MAX_LEN / width] {
                        parity(kind, width, rows, endian);
                    }
                }
            });
        }
    });
}

#[test]
#[ignore = "requires Mesa lavapipe"]
fn lavapipe_checks_connectivity_on_encode_only() {
    for big_endian in [0, 1] {
        let request = Block {
            len: 12 * 257,
            kind: 1,
            big_endian,
            points: 10,
            ..POINT
        };
        let raw = fixture(&request);
        for invalid in [0u32, request.points + 1] {
            let mut corrupt = raw.clone();
            let word = if big_endian == 0 {
                invalid.to_le_bytes()
            } else {
                invalid.to_be_bytes()
            };
            corrupt[raw.len() - 4..].copy_from_slice(&word);
            assert!(oracle::transform(&request, &corrupt).is_none());
            let (status, output) = call_software(&corrupt, Block { ..request });
            assert_eq!(status, INVALID_CONNECTIVITY);
            assert!(output.iter().all(|&byte| byte == 0xa5));
        }

        let valid = oracle::transform(&request, &raw).unwrap();
        assert_eq!(call_software(&raw, Block { ..request }), (OK, valid));
        let decode = Block {
            decode: 1,
            ..request
        };
        let zero_labels = vec![0; raw.len()];
        let expected = oracle::transform(&decode, &zero_labels).unwrap();
        assert_eq!(call_software(&zero_labels, decode), (OK, expected));
    }
}
