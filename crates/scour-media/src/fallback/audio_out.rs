//! Zero-build-dependency native PCM (`i16` interleaved, 1 or 2 channels) audio
//! output: `dlopen` PulseAudio / ALSA on Unix, `libaaudio.so` on Android,
//! `winmm` on Windows, and `AudioToolbox` on macOS.

pub(super) struct Sink {
    rate: u32,
    channels: u16,
    inner: imp::Out,
}

impl Sink {
    pub(super) fn open(rate: u32, channels: u16) -> Option<Self> {
        if !(8_000..=192_000).contains(&rate) || !matches!(channels, 1 | 2) {
            return None;
        }
        Some(Self {
            rate,
            channels,
            inner: imp::Out::open(rate, channels)?,
        })
    }

    pub(super) fn matches(&self, rate: u32, channels: u16) -> bool {
        self.rate == rate && self.channels == channels
    }

    pub(super) fn write(&mut self, samples: &[i16]) {
        if !samples.is_empty() {
            self.inner.write(samples);
        }
    }

    pub(super) fn flush(&mut self) {
        self.inner.flush();
    }
}

#[cfg(all(unix, not(target_vendor = "apple"), not(target_os = "android")))]
mod imp {
    use std::ffi::{c_char, c_int, c_long, c_uint, c_void};
    use std::sync::OnceLock;

    type P = *mut c_void;

    #[repr(C)]
    struct PaSampleSpec {
        format: c_int,
        rate: u32,
        channels: u8,
    }

    #[repr(C)]
    struct PaBufferAttr {
        maxlength: u32,
        tlength: u32,
        prebuf: u32,
        minreq: u32,
        fragsize: u32,
    }

    pub(super) struct PulseApi {
        new: unsafe extern "C" fn(
            *const c_char,
            *const c_char,
            c_int,
            *const c_char,
            *const c_char,
            *const PaSampleSpec,
            P,
            *const PaBufferAttr,
            *mut c_int,
        ) -> P,
        write: unsafe extern "C" fn(P, *const c_void, usize, *mut c_int) -> c_int,
        flush: unsafe extern "C" fn(P, *mut c_int) -> c_int,
        free: unsafe extern "C" fn(P),
    }

    pub(super) struct AlsaApi {
        open: unsafe extern "C" fn(*mut P, *const c_char, c_int, c_int) -> c_int,
        set_params:
            unsafe extern "C" fn(P, c_int, c_int, c_uint, c_uint, c_int, c_uint) -> c_int,
        writei: unsafe extern "C" fn(P, *const c_void, c_long) -> c_long,
        recover: unsafe extern "C" fn(P, c_int, c_int) -> c_int,
        drop: unsafe extern "C" fn(P) -> c_int,
        prepare: unsafe extern "C" fn(P) -> c_int,
        close: unsafe extern "C" fn(P) -> c_int,
    }

    unsafe fn sym<T: Copy>(lib: P, name: &std::ffi::CStr) -> Option<T> {
        // SAFETY: `dlsym` lookup on a valid `dlopen` handle.
        unsafe {
            let p = libc::dlsym(lib, name.as_ptr());
            (!p.is_null()).then(|| std::mem::transmute_copy(&p))
        }
    }

    fn pulse_api() -> Option<&'static PulseApi> {
        static API: OnceLock<Option<PulseApi>> = OnceLock::new();
        API.get_or_init(|| unsafe {
            let lib = libc::dlopen(c"libpulse-simple.so.0".as_ptr(), libc::RTLD_LAZY);
            if lib.is_null() {
                return None;
            }
            Some(PulseApi {
                new: sym(lib, c"pa_simple_new")?,
                write: sym(lib, c"pa_simple_write")?,
                flush: sym(lib, c"pa_simple_flush")?,
                free: sym(lib, c"pa_simple_free")?,
            })
        })
        .as_ref()
    }

    fn alsa_api() -> Option<&'static AlsaApi> {
        static API: OnceLock<Option<AlsaApi>> = OnceLock::new();
        API.get_or_init(|| unsafe {
            let lib = libc::dlopen(c"libasound.so.2".as_ptr(), libc::RTLD_LAZY);
            if lib.is_null() {
                return None;
            }
            Some(AlsaApi {
                open: sym(lib, c"snd_pcm_open")?,
                set_params: sym(lib, c"snd_pcm_set_params")?,
                writei: sym(lib, c"snd_pcm_writei")?,
                recover: sym(lib, c"snd_pcm_recover")?,
                drop: sym(lib, c"snd_pcm_drop")?,
                prepare: sym(lib, c"snd_pcm_prepare")?,
                close: sym(lib, c"snd_pcm_close")?,
            })
        })
        .as_ref()
    }

    pub(super) enum Out {
        Pulse { handle: P, api: &'static PulseApi },
        Alsa {
            handle: P,
            channels: usize,
            api: &'static AlsaApi,
        },
    }

    // SAFETY: `Out` is owned and used exclusively by the single `scour-media` worker thread.
    unsafe impl Send for Out {}

    impl Out {
        pub(super) fn open(rate: u32, channels: u16) -> Option<Self> {
            // PA_STREAM_PLAYBACK = 1, PA_SAMPLE_S16LE = 3 (on little-endian).
            if cfg!(target_endian = "little")
                && let Some(api) = pulse_api()
            {
                let spec = PaSampleSpec {
                    format: 3,
                    rate,
                    channels: channels as u8,
                };
                let attr = PaBufferAttr {
                    maxlength: u32::MAX,
                    tlength: rate * u32::from(channels) * 2 / 10,
                    prebuf: u32::MAX,
                    minreq: u32::MAX,
                    fragsize: u32::MAX,
                };
                let mut err = 0;
                // SAFETY: valid C strings and structs passed to `pa_simple_new`.
                let handle = unsafe {
                    (api.new)(
                        std::ptr::null(),
                        c"Scour".as_ptr(),
                        1,
                        std::ptr::null(),
                        c"preview".as_ptr(),
                        &spec,
                        std::ptr::null_mut(),
                        &attr,
                        &mut err,
                    )
                };
                if !handle.is_null() {
                    return Some(Self::Pulse { handle, api });
                }
            }
            if cfg!(target_endian = "little")
                && let Some(api) = alsa_api()
            {
                let mut handle = std::ptr::null_mut();
                // SAFETY: `snd_pcm_open` + `snd_pcm_set_params` (S16_LE=2, RW_INTERLEAVED=3).
                unsafe {
                    if (api.open)(&mut handle, c"default".as_ptr(), 0, 0) == 0 && !handle.is_null()
                    {
                        if (api.set_params)(
                            handle,
                            2,
                            3,
                            c_uint::from(channels),
                            rate,
                            1,
                            100_000,
                        ) == 0
                        {
                            return Some(Self::Alsa {
                                handle,
                                channels: usize::from(channels),
                                api,
                            });
                        }
                        (api.close)(handle);
                    }
                }
            }
            None
        }

        pub(super) fn write(&mut self, samples: &[i16]) {
            match self {
                Self::Pulse { handle, api } => {
                    let mut err = 0;
                    // SAFETY: `samples` slice valid for `samples.len() * 2` bytes.
                    unsafe {
                        let _ = (api.write)(
                            *handle,
                            samples.as_ptr().cast(),
                            std::mem::size_of_val(samples),
                            &mut err,
                        );
                    }
                }
                Self::Alsa {
                    handle,
                    channels,
                    api,
                } => {
                    let mut frames_left = samples.len() / *channels;
                    let mut offset = 0usize;
                    while frames_left > 0 {
                        // SAFETY: `samples[offset..]` holds `frames_left * channels` `i16` values.
                        let wrote = unsafe {
                            (api.writei)(
                                *handle,
                                samples[offset..].as_ptr().cast(),
                                frames_left as c_long,
                            )
                        };
                        if wrote > 0 {
                            let n = wrote as usize;
                            frames_left = frames_left.saturating_sub(n);
                            offset += n * *channels;
                        } else if wrote < 0 {
                            // SAFETY: recover from ALSA XRUN (`-EPIPE`).
                            let ok = unsafe { (api.recover)(*handle, wrote as c_int, 1) };
                            if ok < 0 {
                                break;
                            }
                        } else {
                            break;
                        }
                    }
                }
            }
        }

        pub(super) fn flush(&mut self) {
            match self {
                Self::Pulse { handle, api } => {
                    let mut err = 0;
                    // SAFETY: valid `pa_simple` handle.
                    unsafe {
                        let _ = (api.flush)(*handle, &mut err);
                    }
                }
                Self::Alsa { handle, api, .. } => {
                    // SAFETY: drop queued frames and re-prepare ALSA stream.
                    unsafe {
                        let _ = (api.drop)(*handle);
                        let _ = (api.prepare)(*handle);
                    }
                }
            }
        }
    }

    impl Drop for Out {
        fn drop(&mut self) {
            match self {
                Self::Pulse { handle, api } => unsafe { (api.free)(*handle) },
                Self::Alsa { handle, api, .. } => unsafe {
                    let _ = (api.drop)(*handle);
                    let _ = (api.close)(*handle);
                },
            }
        }
    }
}

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;
    use std::time::Duration;

    type HWaveOut = *mut c_void;

    #[repr(C)]
    struct WaveFormatEx {
        format_tag: u16,
        channels: u16,
        samples_per_sec: u32,
        avg_bytes_per_sec: u32,
        block_align: u16,
        bits_per_sample: u16,
        cb_size: u16,
    }

    #[repr(C)]
    struct WaveHdr {
        data: *mut u8,
        buffer_length: u32,
        bytes_recorded: u32,
        user: usize,
        flags: u32,
        loops: u32,
        next: *mut WaveHdr,
        reserved: usize,
    }

    #[link(name = "winmm")]
    unsafe extern "system" {
        fn waveOutOpen(
            phwo: *mut HWaveOut,
            device_id: u32,
            pwfx: *const WaveFormatEx,
            callback: usize,
            instance: usize,
            open_flags: u32,
        ) -> u32;
        fn waveOutPrepareHeader(hwo: HWaveOut, pwh: *mut WaveHdr, cbwh: u32) -> u32;
        fn waveOutUnprepareHeader(hwo: HWaveOut, pwh: *mut WaveHdr, cbwh: u32) -> u32;
        fn waveOutWrite(hwo: HWaveOut, pwh: *mut WaveHdr, cbwh: u32) -> u32;
        fn waveOutReset(hwo: HWaveOut) -> u32;
        fn waveOutClose(hwo: HWaveOut) -> u32;
    }

    const WAVE_MAPPER: u32 = u32::MAX;
    const WAVE_FORMAT_PCM: u16 = 1;
    const WHDR_PREPARED: u32 = 0x02;
    const WHDR_INQUEUE: u32 = 0x10;
    const SLOTS: usize = 8;
    const CHUNK_SAMPLES: usize = 2048;

    struct Slot {
        hdr: Box<WaveHdr>,
        pcm: Box<[u8; CHUNK_SAMPLES * 2]>,
    }

    pub(super) struct Out {
        handle: HWaveOut,
        slots: Vec<Slot>,
        cursor: usize,
    }

    unsafe impl Send for Out {}

    impl Out {
        pub(super) fn open(rate: u32, channels: u16) -> Option<Self> {
            let align = channels * 2;
            let wfx = WaveFormatEx {
                format_tag: WAVE_FORMAT_PCM,
                channels,
                samples_per_sec: rate,
                avg_bytes_per_sec: rate * u32::from(align),
                block_align: align,
                bits_per_sample: 16,
                cb_size: 0,
            };
            let mut handle: HWaveOut = std::ptr::null_mut();
            // SAFETY: opens default Windows wave output with no callback.
            if unsafe { waveOutOpen(&mut handle, WAVE_MAPPER, &wfx, 0, 0, 0) } != 0
                || handle.is_null()
            {
                return None;
            }
            let slots = (0..SLOTS)
                .map(|_| Slot {
                    hdr: Box::new(WaveHdr {
                        data: std::ptr::null_mut(),
                        buffer_length: 0,
                        bytes_recorded: 0,
                        user: 0,
                        flags: 0,
                        loops: 0,
                        next: std::ptr::null_mut(),
                        reserved: 0,
                    }),
                    pcm: Box::new([0u8; CHUNK_SAMPLES * 2]),
                })
                .collect();
            Some(Self {
                handle,
                slots,
                cursor: 0,
            })
        }

        pub(super) fn write(&mut self, samples: &[i16]) {
            let hdr_sz = std::mem::size_of::<WaveHdr>() as u32;
            for piece in samples.chunks(CHUNK_SAMPLES) {
                let slot = &mut self.slots[self.cursor];
                self.cursor = (self.cursor + 1) % SLOTS;
                for _ in 0..40 {
                    // SAFETY: single-thread poll of `WHDR_INQUEUE` set/cleared by `winmm`.
                    let flags = unsafe { std::ptr::read_volatile(&raw const slot.hdr.flags) };
                    if (flags & WHDR_INQUEUE) == 0 {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(4));
                }
                unsafe {
                    if (slot.hdr.flags & WHDR_INQUEUE) != 0 {
                        continue;
                    }
                    if (slot.hdr.flags & WHDR_PREPARED) != 0 {
                        let _ = waveOutUnprepareHeader(self.handle, &mut *slot.hdr, hdr_sz);
                    }
                    let byte_len = std::mem::size_of_val(piece);
                    std::ptr::copy_nonoverlapping(
                        piece.as_ptr().cast::<u8>(),
                        slot.pcm.as_mut_ptr(),
                        byte_len,
                    );
                    slot.hdr.data = slot.pcm.as_mut_ptr();
                    slot.hdr.buffer_length = byte_len as u32;
                    slot.hdr.flags = 0;
                    if waveOutPrepareHeader(self.handle, &mut *slot.hdr, hdr_sz) == 0 {
                        let _ = waveOutWrite(self.handle, &mut *slot.hdr, hdr_sz);
                    }
                }
            }
        }

        pub(super) fn flush(&mut self) {
            // SAFETY: returns all queued buffers immediately.
            unsafe {
                let _ = waveOutReset(self.handle);
            }
        }
    }

    impl Drop for Out {
        fn drop(&mut self) {
            let hdr_sz = std::mem::size_of::<WaveHdr>() as u32;
            unsafe {
                let _ = waveOutReset(self.handle);
                for s in &mut self.slots {
                    if (s.hdr.flags & WHDR_PREPARED) != 0 {
                        let _ = waveOutUnprepareHeader(self.handle, &mut *s.hdr, hdr_sz);
                    }
                }
                let _ = waveOutClose(self.handle);
            }
        }
    }
}

#[cfg(target_vendor = "apple")]
mod imp {
    use std::collections::VecDeque;
    use std::ffi::c_void;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    type AudioQueueRef = *mut c_void;

    #[repr(C)]
    struct AudioStreamBasicDescription {
        sample_rate: f64,
        format_id: u32,
        format_flags: u32,
        bytes_per_packet: u32,
        frames_per_packet: u32,
        bytes_per_frame: u32,
        channels_per_frame: u32,
        bits_per_channel: u32,
        reserved: u32,
    }

    #[repr(C)]
    struct AudioQueueBuffer {
        audio_data_bytes_capacity: u32,
        audio_data: *mut u8,
        audio_data_byte_size: u32,
        user_data: *mut c_void,
        packet_description_capacity: u32,
        packet_descriptions: *mut c_void,
        packet_description_count: u32,
    }

    #[link(name = "AudioToolbox", kind = "framework")]
    unsafe extern "C" {
        fn AudioQueueNewOutput(
            format: *const AudioStreamBasicDescription,
            callback: unsafe extern "C" fn(*mut c_void, AudioQueueRef, *mut AudioQueueBuffer),
            user_data: *mut c_void,
            run_loop: *mut c_void,
            run_loop_mode: *mut c_void,
            flags: u32,
            out_aq: *mut AudioQueueRef,
        ) -> i32;
        fn AudioQueueAllocateBuffer(
            aq: AudioQueueRef,
            byte_size: u32,
            out_buf: *mut *mut AudioQueueBuffer,
        ) -> i32;
        fn AudioQueueEnqueueBuffer(
            aq: AudioQueueRef,
            buf: *mut AudioQueueBuffer,
            num_pkt_descs: u32,
            pkt_descs: *const c_void,
        ) -> i32;
        fn AudioQueueStart(aq: AudioQueueRef, start_time: *const c_void) -> i32;
        fn AudioQueueStop(aq: AudioQueueRef, immediate: u8) -> i32;
        fn AudioQueueDispose(aq: AudioQueueRef, immediate: u8) -> i32;
    }

    // 'lpcm' = 0x6c70636d; kLinearPCMFormatFlagIsSignedInteger (4) | IsPacked (8) = 12.
    const FORMAT_LPCM: u32 = 0x6c70_636d;
    const FLAGS_S16LE: u32 = 4 | 8;
    const BUF_SAMPLES: usize = 2048;

    type SharedFifo = Mutex<VecDeque<i16>>;

    unsafe extern "C" fn callback(
        user_data: *mut c_void,
        aq: AudioQueueRef,
        buf: *mut AudioQueueBuffer,
    ) {
        if user_data.is_null() || buf.is_null() {
            return;
        }
        // SAFETY: `user_data` points to `SharedFifo` kept alive until `AudioQueueDispose(_, 1)`.
        unsafe {
            let fifo = &*(user_data as *const SharedFifo);
            let cap_samples = ((*buf).audio_data_bytes_capacity as usize) / 2;
            let dst = std::slice::from_raw_parts_mut((*buf).audio_data.cast::<i16>(), cap_samples);
            if let Ok(mut q) = fifo.lock() {
                for s in dst.iter_mut() {
                    *s = q.pop_front().unwrap_or(0);
                }
            } else {
                dst.fill(0);
            }
            (*buf).audio_data_byte_size = (cap_samples * 2) as u32;
            let _ = AudioQueueEnqueueBuffer(aq, buf, 0, std::ptr::null());
        }
    }

    pub(super) struct Out {
        aq: AudioQueueRef,
        fifo: Arc<SharedFifo>,
        max_queued: usize,
    }

    unsafe impl Send for Out {}

    impl Out {
        pub(super) fn open(rate: u32, channels: u16) -> Option<Self> {
            let bpf = u32::from(channels) * 2;
            let desc = AudioStreamBasicDescription {
                sample_rate: f64::from(rate),
                format_id: FORMAT_LPCM,
                format_flags: FLAGS_S16LE,
                bytes_per_packet: bpf,
                frames_per_packet: 1,
                bytes_per_frame: bpf,
                channels_per_frame: u32::from(channels),
                bits_per_channel: 16,
                reserved: 0,
            };
            let fifo = Arc::new(Mutex::new(VecDeque::with_capacity(rate as usize)));
            let mut aq: AudioQueueRef = std::ptr::null_mut();
            // SAFETY: initializes CoreAudio output queue on its internal worker runloop.
            unsafe {
                if AudioQueueNewOutput(
                    &desc,
                    callback,
                    Arc::as_ptr(&fifo).cast_mut().cast(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    0,
                    &mut aq,
                ) != 0
                    || aq.is_null()
                {
                    return None;
                }
                for _ in 0..3 {
                    let mut buf: *mut AudioQueueBuffer = std::ptr::null_mut();
                    if AudioQueueAllocateBuffer(aq, (BUF_SAMPLES * 2) as u32, &mut buf) == 0
                        && !buf.is_null()
                    {
                        std::slice::from_raw_parts_mut((*buf).audio_data, BUF_SAMPLES * 2).fill(0);
                        (*buf).audio_data_byte_size = (BUF_SAMPLES * 2) as u32;
                        let _ = AudioQueueEnqueueBuffer(aq, buf, 0, std::ptr::null());
                    }
                }
                if AudioQueueStart(aq, std::ptr::null()) != 0 {
                    let _ = AudioQueueDispose(aq, 1);
                    return None;
                }
            }
            Some(Self {
                aq,
                fifo,
                max_queued: (rate as usize * usize::from(channels)) / 6,
            })
        }

        pub(super) fn write(&mut self, samples: &[i16]) {
            for chunk in samples.chunks(1024) {
                for _ in 0..40 {
                    let len = self.fifo.lock().map_or(0, |q| q.len());
                    if len <= self.max_queued {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(4));
                }
                if let Ok(mut q) = self.fifo.lock() {
                    q.extend(chunk.iter().copied());
                }
            }
        }

        pub(super) fn flush(&mut self) {
            if let Ok(mut q) = self.fifo.lock() {
                q.clear();
            }
        }
    }

    impl Drop for Out {
        fn drop(&mut self) {
            // SAFETY: synchronous stop and disposal before `self.fifo` drops.
            unsafe {
                let _ = AudioQueueStop(self.aq, 1);
                let _ = AudioQueueDispose(self.aq, 1);
            }
        }
    }
}

#[cfg(target_os = "android")]
mod imp {
    use std::ffi::{c_int, c_void};
    use std::sync::OnceLock;

    type P = *mut c_void;

    pub(super) struct AAudioApi {
        create_builder: unsafe extern "C" fn(*mut P) -> i32,
        set_rate: unsafe extern "C" fn(P, i32),
        set_channels: unsafe extern "C" fn(P, i32),
        set_format: unsafe extern "C" fn(P, i32),
        open_stream: unsafe extern "C" fn(P, *mut P) -> i32,
        delete_builder: unsafe extern "C" fn(P) -> i32,
        request_start: unsafe extern "C" fn(P) -> i32,
        request_pause: unsafe extern "C" fn(P) -> i32,
        request_flush: unsafe extern "C" fn(P) -> i32,
        write: unsafe extern "C" fn(P, *const c_void, i32, i64) -> i32,
        close: unsafe extern "C" fn(P) -> i32,
    }

    unsafe fn sym<T: Copy>(lib: P, name: &std::ffi::CStr) -> Option<T> {
        // SAFETY: `dlsym` lookup on a valid `dlopen` handle.
        unsafe {
            let p = libc::dlsym(lib, name.as_ptr());
            (!p.is_null()).then(|| std::mem::transmute_copy(&p))
        }
    }

    fn api() -> Option<&'static AAudioApi> {
        static API: OnceLock<Option<AAudioApi>> = OnceLock::new();
        API.get_or_init(|| unsafe {
            let lib = libc::dlopen(c"libaaudio.so".as_ptr(), libc::RTLD_LAZY);
            if lib.is_null() {
                return None;
            }
            Some(AAudioApi {
                create_builder: sym(lib, c"AAudio_createStreamBuilder")?,
                set_rate: sym(lib, c"AAudioStreamBuilder_setSampleRate")?,
                set_channels: sym(lib, c"AAudioStreamBuilder_setChannelCount")?,
                set_format: sym(lib, c"AAudioStreamBuilder_setFormat")?,
                open_stream: sym(lib, c"AAudioStreamBuilder_openStream")?,
                delete_builder: sym(lib, c"AAudioStreamBuilder_delete")?,
                request_start: sym(lib, c"AAudioStream_requestStart")?,
                request_pause: sym(lib, c"AAudioStream_requestPause")?,
                request_flush: sym(lib, c"AAudioStream_requestFlush")?,
                write: sym(lib, c"AAudioStream_write")?,
                close: sym(lib, c"AAudioStream_close")?,
            })
        })
        .as_ref()
    }

    pub(super) struct Out {
        stream: P,
        channels: usize,
        api: &'static AAudioApi,
    }

    // SAFETY: `Out` is owned and used exclusively by the single `scour-media` worker thread.
    unsafe impl Send for Out {}

    impl Out {
        pub(super) fn open(rate: u32, channels: u16) -> Option<Self> {
            let api = api()?;
            let mut builder: P = std::ptr::null_mut();
            let mut stream: P = std::ptr::null_mut();
            // SAFETY: NDK AAudio builder lifecycle (`AAUDIO_FORMAT_PCM_I16 = 1`).
            unsafe {
                if (api.create_builder)(&mut builder) != 0 || builder.is_null() {
                    return None;
                }
                (api.set_rate)(builder, rate as i32);
                (api.set_channels)(builder, c_int::from(channels));
                (api.set_format)(builder, 1);
                let opened = (api.open_stream)(builder, &mut stream);
                let _ = (api.delete_builder)(builder);
                if opened != 0 || stream.is_null() {
                    return None;
                }
                if (api.request_start)(stream) != 0 {
                    let _ = (api.close)(stream);
                    return None;
                }
            }
            Some(Self {
                stream,
                channels: usize::from(channels),
                api,
            })
        }

        pub(super) fn write(&mut self, samples: &[i16]) {
            let mut frames_left = samples.len() / self.channels;
            let mut offset = 0usize;
            while frames_left > 0 {
                let batch = frames_left.min(4096) as i32;
                // SAFETY: `samples[offset..]` holds at least `batch * channels` `i16` values.
                let wrote = unsafe {
                    (self.api.write)(
                        self.stream,
                        samples[offset..].as_ptr().cast(),
                        batch,
                        200_000_000,
                    )
                };
                if wrote > 0 {
                    let n = wrote as usize;
                    frames_left = frames_left.saturating_sub(n);
                    offset += n * self.channels;
                } else {
                    break;
                }
            }
        }

        pub(super) fn flush(&mut self) {
            // SAFETY: AAudio requires pause before flush, then restart.
            unsafe {
                let _ = (self.api.request_pause)(self.stream);
                let _ = (self.api.request_flush)(self.stream);
                let _ = (self.api.request_start)(self.stream);
            }
        }
    }

    impl Drop for Out {
        fn drop(&mut self) {
            // SAFETY: closes the AAudio stream on worker drop.
            unsafe {
                let _ = (self.api.close)(self.stream);
            }
        }
    }
}

#[cfg(not(any(unix, windows)))]
mod imp {
    pub(super) struct Out;
    impl Out {
        pub(super) fn open(_: u32, _: u16) -> Option<Self> {
            None
        }
        pub(super) fn write(&mut self, _: &[i16]) {}
        pub(super) fn flush(&mut self) {}
    }
}
