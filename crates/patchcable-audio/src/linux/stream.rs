//! Our own streams. PipeWire runs their callbacks on its real-time audio thread.

use std::io::Cursor;
use std::sync::Arc;

use libspa::param::ParamType;
use libspa::param::audio::{AudioFormat as SampleFormat, AudioInfoRaw, MAX_CHANNELS};
use libspa::pod::serialize::PodSerializer;
use libspa::pod::{Object, Pod, Value};
use libspa::utils::{Direction, SpaTypes};
use patchcable_core::backend::{AudioFormat, BackendError, CaptureCallback, RenderCallback};
use pipewire::core::CoreRc;
use pipewire::properties::properties;
use pipewire::stream::{StreamFlags, StreamListener, StreamRc};

use super::failed;
use crate::gate::Gate;

/// PipeWire converts to and from the device's own rate.
const SAMPLE_RATE: u32 = 48_000;
/// How much audio to ask for at a time. PipeWire may use more if another program asks for it.
const LATENCY: &str = "512/48000";
const SCRATCH_SAMPLES: usize = 4096;
const SAMPLE_SIZE: usize = size_of::<f32>();

pub enum Callback {
    Capture(CaptureCallback),
    Render(RenderCallback),
}

/// The main thread can close this without waiting for PipeWire.
pub type SharedCallback = Arc<Gate<Callback>>;

/// Belongs to the audio thread.
struct Context {
    callback: SharedCallback,
    format: AudioFormat,
    scratch: Box<[f32]>,
}

/// Fields drop in order, so the audio stops before its context goes.
pub struct Stream {
    stream: Connected,
    _listener: StreamListener<Context>,
}

struct Connected(StreamRc);

impl Drop for Connected {
    fn drop(&mut self) {
        // This waits for the audio thread. It fails only if the stream is already disconnected.
        let _ = self.0.disconnect();
    }
}

impl Stream {
    /// Opens a stream that is not connected to anything yet.
    pub fn open(
        core: &CoreRc,
        callback: SharedCallback,
        is_capture: bool,
        channels: u32,
    ) -> Result<Self, BackendError> {
        let properties = properties! {
            "media.type" => "Audio",
            "media.category" => if is_capture { "Capture" } else { "Playback" },
            "media.name" => "PatchCable",
            "node.description" => "PatchCable",
            "node.latency" => LATENCY,
            // We make the links ourselves, so that a stream never moves to another device on its own.
            "node.autoconnect" => "false",
            "state.restore-props" => "false",
            "state.restore-target" => "false",
        };
        let stream = StreamRc::new(core.clone(), "patchcable", properties)
            .map_err(failed("Could not create a stream"))?;

        let format = AudioFormat::new(SAMPLE_RATE, channels);
        let context = Context {
            callback,
            format,
            scratch: vec![0.0; SCRATCH_SAMPLES].into(),
        };
        let listener = stream
            .add_local_listener_with_user_data(context)
            .process(|stream, context| {
                if let Some(mut buffer) = stream.dequeue_buffer() {
                    let requested = buffer.requested();
                    if let Some(data) = buffer.datas_mut().first_mut() {
                        context.process(data, requested);
                    }
                }
            })
            .register()
            .map_err(failed("Could not listen to a stream"))?;

        let param = format_param(format)?;
        let pod = Pod::from_bytes(&param).ok_or(BackendError("Bad audio format".into()))?;
        let direction = if is_capture {
            Direction::Input
        } else {
            Direction::Output
        };
        let flags = StreamFlags::MAP_BUFFERS | StreamFlags::RT_PROCESS;
        stream
            .connect(direction, None, flags, &mut [pod])
            .map_err(failed("Could not start a stream"))?;
        Ok(Self {
            stream: Connected(stream),
            _listener: listener,
        })
    }

    /// The stream's node, once PipeWire has made it.
    pub fn node(&self) -> Option<u32> {
        let id = self.stream.0.node_id();
        (id != pipewire::constants::ID_ANY).then_some(id)
    }
}

fn format_param(format: AudioFormat) -> Result<Vec<u8>, BackendError> {
    let mut position = [0; MAX_CHANNELS];
    if format.channels == 1 {
        position[0] = libspa::sys::SPA_AUDIO_CHANNEL_MONO;
    } else {
        position[0] = libspa::sys::SPA_AUDIO_CHANNEL_FL;
        position[1] = libspa::sys::SPA_AUDIO_CHANNEL_FR;
    }
    let mut info = AudioInfoRaw::new();
    info.set_format(SampleFormat::F32LE);
    info.set_rate(format.sample_rate);
    info.set_channels(format.channels);
    info.set_position(position);
    let object = Value::Object(Object {
        type_: SpaTypes::ObjectParamFormat.as_raw(),
        id: ParamType::EnumFormat.as_raw(),
        properties: info.into(),
    });
    PodSerializer::serialize(Cursor::new(Vec::new()), &object)
        .map(|(cursor, _)| cursor.into_inner())
        .map_err(failed("Bad audio format"))
}

impl Context {
    /// Runs on the audio thread: it must not allocate, lock or wait.
    fn process(&mut self, data: &mut libspa::buffer::Data, requested: u64) {
        let Self {
            callback,
            format,
            scratch,
        } = self;
        let frame_size = SAMPLE_SIZE * format.channels as usize;
        let start = data.chunk().offset() as usize;
        let recorded = data.chunk().size() as usize;
        let Some(bytes) = data.data() else {
            return;
        };

        let mut written = None;
        callback.run(|callback| match callback {
            Callback::Capture(capture) => {
                let end = (start + recorded).min(bytes.len());
                let recorded = bytes.get(start..end).unwrap_or_default();
                for piece in recorded.chunks(SCRATCH_SAMPLES * SAMPLE_SIZE) {
                    let (samples, _) = piece.as_chunks::<SAMPLE_SIZE>();
                    for (to, from) in scratch.iter_mut().zip(samples) {
                        *to = f32::from_le_bytes(*from);
                    }
                    capture(&scratch[..samples.len()], *format);
                }
            }
            Callback::Render(render) => {
                let mut size = bytes.len() / frame_size;
                if requested > 0 {
                    size = size.min(requested as usize);
                }
                size *= frame_size;
                for piece in bytes[..size].chunks_mut(SCRATCH_SAMPLES * SAMPLE_SIZE) {
                    let (samples, _) = piece.as_chunks_mut::<SAMPLE_SIZE>();
                    let block = &mut scratch[..samples.len()];
                    render(block, *format);
                    for (to, from) in samples.iter_mut().zip(block) {
                        *to = from.to_le_bytes();
                    }
                }
                written = Some(size);
            }
        });
        if let Some(size) = written {
            let chunk = data.chunk_mut();
            *chunk.offset_mut() = 0;
            *chunk.stride_mut() = frame_size as i32;
            *chunk.size_mut() = size as u32;
        }
    }
}
