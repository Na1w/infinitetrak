use infinitedsp_core::core::audio_param::AudioParam;
use infinitedsp_core::core::channels::Mono;
use infinitedsp_core::core::frame_processor::FrameProcessor;
use infinitedsp_core::core::parameter::Parameter;
use infinitedsp_core::core::static_dsp_chain::StaticDspChain;
use infinitedsp_core::effects::filter::ladder_filter::LadderFilter;
use infinitedsp_core::effects::utility::bypass::Bypass;
use infinitedsp_core::effects::utility::dc_source::DcSource;
use infinitedsp_core::effects::utility::gain::Gain;
use infinitedsp_core::synthesis::envelope::{Adsr, Trigger};
use infinitedsp_core::synthesis::lfo::{Lfo, LfoWaveform};
use infinitedsp_core::synthesis::oscillator::{Oscillator, Waveform};

use crate::core::{Instrument, ModuleConfig, WaveformType};

struct RuntimeModule {
    processor: Box<dyn FrameProcessor<Mono> + Send>,
    params: Vec<Parameter>,
    bypass_param: Parameter,
    config_type: ModuleConfig,
}

pub struct SynthVoice {
    modules: Vec<RuntimeModule>,
    triggers: Vec<Trigger>,
    pitch: Parameter,
    gate: Parameter,
    sample_rate: f32,
}

impl SynthVoice {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            modules: Vec::new(),
            triggers: Vec::new(),
            pitch: Parameter::new(440.0),
            gate: Parameter::new(0.0),
            sample_rate,
        }
    }

    pub fn build(&mut self, instrument: &Instrument) {
        self.modules.clear();
        self.triggers.clear();

        for config in &instrument.modules {
            match config {
                ModuleConfig::Oscillator {
                    waveform,
                    pitch_offset: _,
                    detune: _,
                    pitch_env_amount,
                    pitch_env_decay,
                    bypass,
                } => {
                    let wave = match waveform {
                        WaveformType::Sine => Waveform::Sine,
                        WaveformType::Square => Waveform::Square,
                        WaveformType::Saw => Waveform::Saw,
                        WaveformType::Triangle => Waveform::Triangle,
                        WaveformType::Noise => Waveform::WhiteNoise,
                    };

                    let bypass_param = Parameter::new(if *bypass { 0.0 } else { 1.0 });

                    let processor: Box<dyn FrameProcessor<Mono> + Send> = if *pitch_env_amount > 0.0 {
                        let p_pe_amount = Parameter::new(*pitch_env_amount);
                        let p_pe_decay = Parameter::new(*pitch_env_decay);

                        let base_pitch = DcSource::new(AudioParam::Linked(self.pitch.clone()));

                        let pe_env = Adsr::new(
                            AudioParam::Linked(self.gate.clone()),
                            AudioParam::Static(0.001),
                            AudioParam::Linked(p_pe_decay.clone()),
                            AudioParam::Static(0.0),
                            AudioParam::Static(0.01),
                        );
                        self.triggers.push(pe_env.create_trigger());

                        let pe_gain = Gain::new(AudioParam::Linked(p_pe_amount.clone()));

                        let env_chain = StaticDspChain::new(pe_env, self.sample_rate).and(pe_gain);

                        let freq_mod = StaticDspChain::new(base_pitch, self.sample_rate)
                            .and_mix(1.0, env_chain);

                        let mut osc = Oscillator::new(AudioParam::Dynamic(Box::new(freq_mod)), wave);
                        osc.set_sample_rate(self.sample_rate);

                        let bypassed_osc = Bypass::new(osc, !*bypass);
                        
                        self.modules.push(RuntimeModule {
                            processor: Box::new(bypassed_osc),
                            params: vec![p_pe_amount, p_pe_decay],
                            bypass_param,
                            config_type: config.clone(),
                        });
                        continue;
                    } else {
                        let mut osc = Oscillator::new(AudioParam::Linked(self.pitch.clone()), wave);
                        osc.set_sample_rate(self.sample_rate);
                        Box::new(Bypass::new(osc, !*bypass))
                    };

                    self.modules.push(RuntimeModule {
                        processor,
                        params: vec![],
                        bypass_param,
                        config_type: config.clone(),
                    });
                }
                ModuleConfig::Filter {
                    cutoff,
                    resonance,
                    bypass,
                } => {
                    let p_cutoff = Parameter::new(*cutoff);
                    let p_res = Parameter::new(*resonance);
                    let bypass_param = Parameter::new(if *bypass { 0.0 } else { 1.0 });

                    let mut filter = LadderFilter::new(
                        AudioParam::Linked(p_cutoff.clone()),
                        AudioParam::Linked(p_res.clone()),
                    );
                    filter.set_sample_rate(self.sample_rate);

                    let bypassed_filter = Bypass::new(filter, !*bypass);

                    self.modules.push(RuntimeModule {
                        processor: Box::new(bypassed_filter),
                        params: vec![p_cutoff, p_res],
                        bypass_param,
                        config_type: config.clone(),
                    });
                }
                ModuleConfig::Adsr {
                    attack,
                    decay,
                    sustain,
                    release,
                    bypass,
                } => {
                    let p_a = Parameter::new(*attack);
                    let p_d = Parameter::new(*decay);
                    let p_s = Parameter::new(*sustain);
                    let p_r = Parameter::new(*release);
                    let bypass_param = Parameter::new(if *bypass { 0.0 } else { 1.0 });

                    let env = Adsr::new(
                        AudioParam::Linked(self.gate.clone()),
                        AudioParam::Linked(p_a.clone()),
                        AudioParam::Linked(p_d.clone()),
                        AudioParam::Linked(p_s.clone()),
                        AudioParam::Linked(p_r.clone()),
                    );
                    self.triggers.push(env.create_trigger());

                    let mut vca = Gain::new(AudioParam::Dynamic(Box::new(env)));
                    FrameProcessor::<Mono>::set_sample_rate(&mut vca, self.sample_rate);

                    let bypassed_vca = Bypass::new(vca, !*bypass);

                    self.modules.push(RuntimeModule {
                        processor: Box::new(bypassed_vca),
                        params: vec![p_a, p_d, p_s, p_r],
                        bypass_param,
                        config_type: config.clone(),
                    });
                }
                ModuleConfig::Gain { level, bypass } => {
                    let p_level = Parameter::new(*level);
                    let bypass_param = Parameter::new(if *bypass { 0.0 } else { 1.0 });

                    let mut gain = Gain::new(AudioParam::Linked(p_level.clone()));
                    FrameProcessor::<Mono>::set_sample_rate(&mut gain, self.sample_rate);

                    let bypassed_gain = Bypass::new(gain, !*bypass);

                    self.modules.push(RuntimeModule {
                        processor: Box::new(bypassed_gain),
                        params: vec![p_level],
                        bypass_param,
                        config_type: config.clone(),
                    });
                }
                ModuleConfig::Lfo {
                    waveform,
                    frequency,
                    unipolar,
                    bypass,
                } => {
                    let wave = match waveform {
                        WaveformType::Sine => LfoWaveform::Sine,
                        WaveformType::Square => LfoWaveform::Square,
                        WaveformType::Saw => LfoWaveform::Saw,
                        WaveformType::Triangle => LfoWaveform::Triangle,
                        WaveformType::Noise => LfoWaveform::SampleAndHold,
                    };

                    let p_freq = Parameter::new(*frequency);
                    let bypass_param = Parameter::new(if *bypass { 0.0 } else { 1.0 });

                    let mut lfo = Lfo::new(AudioParam::Linked(p_freq.clone()), wave);
                    lfo.set_sample_rate(self.sample_rate);
                    lfo.set_unipolar(*unipolar);

                    self.modules.push(RuntimeModule {
                        processor: Box::new(Bypass::new(lfo, !*bypass)),
                        params: vec![p_freq],
                        bypass_param,
                        config_type: config.clone(),
                    });
                }
            }
        }
    }


    pub fn update_params(&mut self, freq: f32, instrument: Option<&Instrument>) {
        self.pitch.set(freq);

        if let Some(inst) = instrument {
            let needs_rebuild = if self.modules.len() != inst.modules.len() {
                true
            } else {
                self.modules.iter().zip(&inst.modules).any(|(rt, cfg)| {
                    match (&rt.config_type, cfg) {
                        (
                            ModuleConfig::Oscillator {
                                waveform: w1,
                                pitch_env_amount: a1,
                                bypass: b1,
                                ..
                            },
                            ModuleConfig::Oscillator {
                                waveform: w2,
                                pitch_env_amount: a2,
                                bypass: b2,
                                ..
                            },
                        ) => w1 != w2 || (*a1 > 0.0) != (*a2 > 0.0) || b1 != b2,
                        (
                            ModuleConfig::Filter { bypass: b1, .. },
                            ModuleConfig::Filter { bypass: b2, .. },
                        ) => b1 != b2,
                        (
                            ModuleConfig::Adsr { bypass: b1, .. },
                            ModuleConfig::Adsr { bypass: b2, .. },
                        ) => b1 != b2,
                        (
                            ModuleConfig::Gain { bypass: b1, .. },
                            ModuleConfig::Gain { bypass: b2, .. },
                        ) => b1 != b2,
                        (
                            ModuleConfig::Lfo {
                                waveform: w1,
                                unipolar: u1,
                                bypass: b1,
                                ..
                            },
                            ModuleConfig::Lfo {
                                waveform: w2,
                                unipolar: u2,
                                bypass: b2,
                                ..
                            },
                        ) => w1 != w2 || u1 != u2 || b1 != b2,
                        _ => true,
                    }
                })
            };

            if needs_rebuild {
                self.build(inst);
            } else {
                for (rt, cfg) in self.modules.iter_mut().zip(&inst.modules) {
                    rt.config_type = cfg.clone();
                    match (cfg, &rt.params) {
                        (
                            ModuleConfig::Oscillator {
                                pitch_env_amount,
                                pitch_env_decay,
                                bypass,
                                ..
                            },
                            params,
                        ) => {
                            rt.bypass_param.set(if *bypass { 0.0 } else { 1.0 });
                            if !params.is_empty() {
                                params[0].set(*pitch_env_amount);
                                params[1].set(*pitch_env_decay);
                            }
                        }
                        (ModuleConfig::Filter { cutoff, resonance, bypass }, params) => {
                            rt.bypass_param.set(if *bypass { 0.0 } else { 1.0 });
                            if params.len() >= 2 {
                                params[0].set(*cutoff);
                                params[1].set(*resonance);
                            }
                        }
                        (
                            ModuleConfig::Adsr {
                                attack,
                                decay,
                                sustain,
                                release,
                                bypass,
                            },
                            params,
                        ) => {
                            rt.bypass_param.set(if *bypass { 0.0 } else { 1.0 });
                            if params.len() >= 4 {
                                params[0].set(*attack);
                                params[1].set(*decay);
                                params[2].set(*sustain);
                                params[3].set(*release);
                            }
                        }
                        (ModuleConfig::Gain { level, bypass }, params) => {
                            rt.bypass_param.set(if *bypass { 0.0 } else { 1.0 });
                            if !params.is_empty() {
                                params[0].set(*level);
                            }
                        }
                        (ModuleConfig::Lfo { frequency, bypass, .. }, params) => {
                            rt.bypass_param.set(if *bypass { 0.0 } else { 1.0 });
                            if !params.is_empty() {
                                params[0].set(*frequency);
                            }
                        }
                    }
                }
            }
        }
    }

    pub fn trigger(&mut self) {
        self.gate.set(1.0);
        for trigger in &self.triggers {
            trigger.fire();
        }
    }

    pub fn release(&mut self) {
        self.gate.set(0.0);
    }
}

impl FrameProcessor<Mono> for SynthVoice {
    fn process(&mut self, buffer: &mut [f32], sample_index: u64) {
        for module in &mut self.modules {
            module.processor.process(buffer, sample_index);
        }
    }

    fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        for module in &mut self.modules {
            module.processor.set_sample_rate(sample_rate);
        }
    }

    fn latency_samples(&self) -> u32 {
        self.modules
            .iter()
            .map(|m| m.processor.latency_samples())
            .sum()
    }

    fn name(&self) -> &str {
        "SynthVoice"
    }

    fn visualize(&self, indent: usize) -> String {
        let mut output = String::new();
        for module in &self.modules {
            output.push_str(&module.processor.visualize(indent));
            output.push('\n');
        }
        output
    }
}
