//! CPAL output for the guitar audio renderer.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, StreamConfig};

/// Something that fills interleaved f32 audio buffers on the audio thread.
pub trait AudioRender: Send + 'static {
    fn render(&mut self, out: &mut [f32], channels: usize);
    /// Number of body modes (shown in the status line).
    fn body_modes(&self) -> usize {
        0
    }
}

pub struct AudioOut {
    _stream: cpal::Stream,
    pub sample_rate: u32,
    pub channels: u16,
    pub body_modes: usize,
}

/// Open the default output device and run the renderer built by `make`
/// (called once with the device sample rate).
pub fn start_with<R, F>(make: F) -> Result<AudioOut, String>
where
    R: AudioRender,
    F: FnOnce(f32) -> R,
{
    let host = cpal::default_host();
    let device = host.default_output_device().ok_or("no audio output device")?;
    let supported = device.default_output_config().map_err(|e| e.to_string())?;
    let format = supported.sample_format();
    let config: StreamConfig = supported.into();
    let renderer = make(config.sample_rate as f32);
    let modes = renderer.body_modes();

    let stream = match format {
        SampleFormat::F32 => build::<f32, R>(&device, config.clone(), renderer),
        SampleFormat::I16 => build::<i16, R>(&device, config.clone(), renderer),
        SampleFormat::U16 => build::<u16, R>(&device, config.clone(), renderer),
        SampleFormat::I32 => build::<i32, R>(&device, config.clone(), renderer),
        SampleFormat::F64 => build::<f64, R>(&device, config.clone(), renderer),
        other => return Err(format!("unsupported sample format {other}")),
    }?;
    stream.play().map_err(|e| e.to_string())?;
    Ok(AudioOut { _stream: stream, sample_rate: config.sample_rate as u32, channels: config.channels, body_modes: modes })
}

fn build<T, R>(device: &cpal::Device, config: StreamConfig, mut renderer: R) -> Result<cpal::Stream, String>
where
    T: SizedSample + FromSample<f32>,
    R: AudioRender,
{
    let channels = config.channels as usize;
    let mut scratch: Vec<f32> = Vec::with_capacity(8192);
    device
        .build_output_stream(
            config,
            move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
                scratch.resize(data.len(), 0.0);
                renderer.render(&mut scratch, channels);
                for (d, s) in data.iter_mut().zip(&scratch) {
                    *d = T::from_sample(*s);
                }
            },
            |err| eprintln!("audio stream error: {err}"),
            None,
        )
        .map_err(|e| e.to_string())
}
