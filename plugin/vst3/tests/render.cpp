#include "pluginterfaces/vst/ivstaudioprocessor.h"
#include "pluginterfaces/vst/ivstcomponent.h"
#include "pluginterfaces/vst/ivstprocesscontext.h"
#include "pluginterfaces/vst/ivstmidicontrollers.h"
#include "pluginterfaces/vst/ivsteditcontroller.h"
#include "public.sdk/source/common/memorystream.h"
#include "public.sdk/source/vst/vstpresetfile.h"
#include "public.sdk/source/vst/hosting/eventlist.h"
#include "public.sdk/source/vst/hosting/hostclasses.h"
#include "public.sdk/source/vst/hosting/module.h"
#include "public.sdk/source/vst/hosting/parameterchanges.h"
#include "public.sdk/source/vst/hosting/plugprovider.h"

#include <algorithm>
#include <array>
#include <cmath>
#include <chrono>
#include <cstdint>
#include <filesystem>
#include <fstream>
#include <iostream>
#include <iomanip>
#include <numeric>
#include <stdexcept>
#include <vector>
#ifdef __linux__
#include <time.h>
#endif

using namespace Steinberg;
using namespace Steinberg::Vst;

namespace {
constexpr int rate = 48000;
constexpr int block = 128;
constexpr int controlCount = 22;
constexpr ParamID programId = 4;

bool isContinuous(ParamID id) {
    return id < controlCount && id != 3 && id != programId && id != 16 && id != 17;
}
using Frame = std::array<float, 2>;
using Audio = std::vector<Frame>;

void require(bool condition, const std::string& message) {
    if (!condition) throw std::runtime_error(message);
}

struct Note {
    int frame;
    int key;
    int velocity;
    int id;
};
struct Point {
    int frame;
    ParamID parameter;
    double value;
};
struct Score {
    int length;
    std::vector<Note> notes;
    std::vector<Point> points;
};

// Four bars at 120 BPM. Bass and staggered voicings sustain beneath an
// eighth-note figure. Note IDs pair overlapped voices independently of pitch.
Score score() {
    constexpr int beat = rate / 2;
    constexpr int bar = 4 * beat;
    Score result{4 * bar + rate / 2, {}, {}};
    const int roots[]{38, 34, 41, 36};
    const int voicings[][3]{{53, 57, 64}, {53, 57, 60}, {52, 57, 60}, {52, 55, 62}};
    int id = 0;
    auto add = [&](int start, int length, int key, int velocity) {
        result.notes.push_back({start, key, velocity, id});
        result.notes.push_back({start + length, key, 0, id++});
    };
    for (int section = 0; section < 4; ++section) {
        const auto start = section * bar + 37;
        add(start, 3 * beat + beat / 2, roots[section], 97);
        for (int i = 0; i < 3; ++i) {
            add(start + i * 511, 3 * beat + beat / 4, voicings[section][i], 60 + i * 4);
        }
        for (int i = 0; i < 8; ++i) {
            const auto swing = (i % 2) * 888;
            add(start + i * beat / 2 + swing, beat / 4, voicings[section][i % 3] + 12,
                (i % 3 == 0) ? 88 : 68);
        }
        result.points.push_back({start + beat + 11, 0, 0.25 + section * 0.12});
        result.points.push_back({start + 2 * beat + 91, 1, 0.10 + section * 0.24});
        if (section == 1 || section == 3)
            result.points.push_back({start + 3 * beat + 41, 3, section == 1 ? 0.0 : 1.0});
    }
    std::stable_sort(result.notes.begin(), result.notes.end(),
                     [](const Note& a, const Note& b) { return a.frame < b.frame; });
    return result;
}

// Compare elapsed time with CPU actually consumed by the calling thread.
struct Timing {
    std::vector<double> elapsed;
#ifdef __linux__
    double maxCpu = 0.;
    std::size_t cpuOverBudget = 0;

    static double threadMicros() {
        timespec t{};
        require(clock_gettime(CLOCK_THREAD_CPUTIME_ID, &t) == 0, "read process-thread CPU clock");
        return static_cast<double>(t.tv_sec) * 1e6 + t.tv_nsec / 1e3;
    }
#endif
};

struct Plugin {
    PlugProvider provider;
    IPtr<IComponent> component;
    IPtr<IAudioProcessor> processor;
    IPtr<IEditController> controller;
    bool active = false;
    int32 processMode = kOffline;

    Plugin(const VST3::Hosting::PluginFactory& factory, const VST3::Hosting::ClassInfo& info)
        : provider(factory, info) {
        require(provider.initialize(), "host could not initialize plug-in");
        component = provider.getComponentPtr();
        controller = provider.getControllerPtr();
        processor = U::cast<IAudioProcessor>(component);
        require(component && processor && controller, "missing processor or controller");
    }

    void start(int maxBlock, int32 mode = kOffline) {
        processMode = mode;
        require(component->activateBus(kEvent, kInput, 0, true) == kResultOk, "event bus");
        require(component->activateBus(kAudio, kOutput, 0, true) == kResultOk, "stereo bus");
        ProcessSetup setup{processMode, kSample32, maxBlock, rate};
        require(processor->setupProcessing(setup) == kResultOk, "setupProcessing");
        require(component->setActive(true) == kResultOk, "setActive");
        require(processor->setProcessing(true) == kResultOk, "setProcessing");
        active = true;
    }

    ~Plugin() {
        if (active) {
            processor->setProcessing(false);
            component->setActive(false);
        }
    }

    void restore(MemoryStream& stream) {
        require(stream.seek(0, IBStream::kIBSeekSet, nullptr) == kResultOk, "seek processor state");
        require(component->setState(&stream) == kResultOk, "restore processor state");
        require(stream.seek(0, IBStream::kIBSeekSet, nullptr) == kResultOk, "seek controller state");
        require(controller->setComponentState(&stream) == kResultOk, "restore controller state");
    }

    Audio render(const Score& music, int partition, Timing* timing = nullptr,
                 int64 transportStart = -1) {
        Audio result(music.length);
        std::array<float, 1024> left{}, right{};
        require(partition > 0 && partition <= static_cast<int>(left.size()), "invalid block size");
        float* channels[] = {left.data(), right.data()};
        AudioBusBuffers output{};
        output.numChannels = 2;
        output.channelBuffers32 = channels;
        EventList events;
        ParameterChanges changes(controlCount + 3);
        // The score uses step automation. VST3 continuous queues interpolate
        // between points, so each step needs a held-value anchor one sample
        // before its target (unless the target is the block's first sample).
        std::array<double, controlCount> prior{};
        for (ParamID id = 0; id < prior.size(); ++id)
            prior[id] = controller->getParamNormalized(id);
        std::size_t n = 0, p = 0;
        for (int start = 0; start < music.length; start += partition) {
            const int size = std::min(partition, music.length - start);
            events.clear();
            changes.clearQueue();
            while (n < music.notes.size() && music.notes[n].frame < start + size) {
                const auto& item = music.notes[n++];
                Event event{};
                event.sampleOffset = item.frame - start;
                event.type = item.velocity ? Event::kNoteOnEvent : Event::kNoteOffEvent;
                if (item.velocity) {
                    event.noteOn.pitch = static_cast<int16>(item.key);
                    event.noteOn.velocity = static_cast<float>(item.velocity) / 127.0f;
                    event.noteOn.noteId = item.id;
                } else {
                    event.noteOff.pitch = static_cast<int16>(item.key);
                    event.noteOff.noteId = item.id;
                }
                require(events.addEvent(event) == kResultOk, "add note");
            }
            while (p < music.points.size() && music.points[p].frame < start + size) {
                const auto& item = music.points[p++];
                int32 index{};
                auto* queue = changes.addParameterData(item.parameter, index);
                require(queue != nullptr, "create automation queue");
                const int offset = item.frame - start;
                if (isContinuous(item.parameter) && offset > 0)
                    require(queue->addPoint(offset - 1, prior[item.parameter], index) == kResultOk,
                            "add step anchor");
                require(queue->addPoint(offset, item.value, index) == kResultOk, "add automation point");
                if (item.parameter < prior.size()) prior[item.parameter] = item.value;
            }
            ProcessData data{};
            data.processMode = processMode;
            data.symbolicSampleSize = kSample32;
            data.numSamples = size;
            data.numOutputs = 1;
            data.outputs = &output;
            data.inputEvents = &events;
            data.inputParameterChanges = &changes;
            ProcessContext context{};
            if (transportStart >= 0) {
                context.state = ProcessContext::kPlaying;
                context.sampleRate = rate;
                context.projectTimeSamples = transportStart + start;
                data.processContext = &context;
            }
            output.silenceFlags = 0;
            if (timing) {
#ifdef __linux__
                const double cpuStart = Timing::threadMicros();
#endif
                const auto begin = std::chrono::steady_clock::now();
                const auto status = processor->process(data);
                const auto elapsed = std::chrono::steady_clock::now() - begin;
#ifdef __linux__
                const double cpu = Timing::threadMicros() - cpuStart;
                timing->maxCpu = std::max(timing->maxCpu, cpu);
                if (cpu > 1e6 * size / rate) ++timing->cpuOverBudget;
#endif
                timing->elapsed.push_back(std::chrono::duration<double, std::micro>(elapsed).count());
                require(status == kResultOk, "timed process");
            } else {
                require(processor->process(data) == kResultOk, "process");
            }
            for (int i = 0; i < size; ++i) {
                require(std::isfinite(left[i]) && std::isfinite(right[i]), "non-finite sample");
                result[start + i] = {left[i], right[i]};
            }
        }
        return result;
    }
};

// WAV export is outside the process loop. Preserve any earlier audition.
void writeWave(const std::filesystem::path& path, const Audio& audio) {
    require(!std::filesystem::exists(path), "choose an unused output WAV path");
    std::ofstream out(path, std::ios::binary);
    out.exceptions(std::ios::badbit | std::ios::failbit);
    auto integer = [&](uint32_t value, int bytes) {
        for (int i = 0; i < bytes; ++i) out.put(static_cast<char>((value >> (8 * i)) & 255));
    };
    uint32_t dataSize = static_cast<uint32_t>(audio.size() * 6);
    out.write("RIFF", 4);
    integer(36 + dataSize, 4);
    out.write("WAVEfmt ", 8);
    integer(16, 4);
    integer(1, 2);
    integer(2, 2);
    integer(rate, 4);
    integer(rate * 6, 4);
    integer(6, 2);
    integer(24, 2);
    out.write("data", 4);
    integer(dataSize, 4);
    for (auto frame : audio) {
        for (auto sample : frame) integer(static_cast<int32_t>(std::lround(sample * 8388607.0)), 3);
    }
    out.close();
}

// The published RGSI v1 preset from the four-bar demo (0.48, 0.69, 0.61,
// Offspring), recorded independently of the current serializer.
std::array<unsigned char, 16> legacyDemoState{
    'R','G','S','I',1,1,0,0,0,0x53,0x07,0x75,0xa8,0xd0,0x4e,0x19};

constexpr const char* bankNames[]{"Duet", "Alloy Strike", "Grain Veil", "Rift Bass",
                                  "Feedback Bloom", "Prism Lead", "Tidal Choir"};
constexpr const char* stems[]{"00-duet", "01-alloy-strike", "02-grain-veil", "03-rift-bass",
                               "04-feedback-bloom", "05-prism-lead", "06-tidal-choir"};

void addNote(Score& score, int start, int duration, int key, int velocity) {
    const int noteId = static_cast<int>(score.notes.size()) / 2;
    score.notes.push_back({start, key, velocity, noteId});
    score.notes.push_back({start + duration, key, 0, noteId});
}

Score factoryScore(int program) {
    // At 120 BPM, one sample is one SMF tick at 24,000 PPQ.
    constexpr int beat = rate / 2;
    Score result{0, {}, {}};
    auto add = [&](int start, int duration, int key, int velocity) {
        addNote(result, 37 + start, duration, key, velocity);
    };
    switch (program) {
    case 1: { // Interlocking pitched metal strikes and softer ghost notes.
        const int keys[]{43, 74, 57, 69, 55, 79, 62, 74, 47, 69, 57, 81};
        const int offsets[]{0, 3, 4, 6, 8, 11, 12, 15, 16, 19, 22, 26};
        for (int i=0;i<12;++i)
            add(offsets[i]*beat/4, beat/4, keys[i], i%3 == 0 ? 115 : 63 + (i%4)*6);
        break;
    }
    case 2: // Granular cloud with overlapping sevenths, a low root and quiet entries.
        add(0, 6*beat, 50, 78); add(beat/2, 5*beat, 64, 64);
        add(beat, 4*beat, 72, 55); add(3*beat, 4*beat, 69, 73);
        add(5*beat, 3*beat, 57, 89); break;
    case 3: {
        const int keys[]{38,38,50,41,38,45,36,48,43,38,33,38};
        const int ticks[]{0,3,5,8,12,14,16,17,20,24,27,28};
        for (int i=0;i<12;++i)
            add(ticks[i]*beat/4, (i%4 == 0 ? 3 : 1)*beat/5, keys[i], 108-(i%3)*14);
        break;
    }
    case 4: // A low open fifth and an upper partial arrive before the drone releases.
        add(0, 8*beat, 38, 91); add(beat, 7*beat, 45, 75);
        add(3*beat, 4*beat, 64, 64); break;
    case 5: {
        const int melody[]{74,76,81,79,74,69,71,76,83};
        const int eighths[]{0,1,4,6,9,10,12,14,16};
        for (int i=0;i<9;++i)
            add(eighths[i]*beat/2, (i%3 == 2 ? 3 : 1)*beat/4, melody[i], 87+(i%3)*11);
        break;
    }
    case 6: {
        const int chords[2][4]{{50,57,60,67},{46,53,60,65}};
        for (int section=0;section<2;++section)
            for (int voice=0;voice<4;++voice)
                add(section*4*beat + voice*713, 4*beat - beat/4, chords[section][voice], 68+voice*5);
        break;
    }
    default: throw std::runtime_error("unknown program");
    }
    std::stable_sort(result.notes.begin(), result.notes.end(),
                     [](const Note& a,const Note& b){ return a.frame < b.frame; });
    result.length = result.notes.back().frame + 3*rate;
    return result;
}

void writeMusic(const std::filesystem::path& path, const Score& music) {
    // Format-0 Standard MIDI File. Default tempo is 120 BPM. PPQ=24000,
    // so the host track reproduces these sample positions at 48 kHz.
    std::vector<unsigned char> track;
    auto delta = [&](unsigned ticks) {
        std::array<unsigned char,4> groups{};
        size_t n=0;
        do {
            groups[n++] = static_cast<unsigned char>(ticks & 0x7f);
            ticks >>= 7;
        } while (ticks && n < groups.size());
        while (n) {
            --n;
            track.push_back(groups[n] | (n ? 0x80 : 0));
        }
    };
    int previous=0;
    for (const auto& note : music.notes) {
        delta(note.frame - previous);
        previous=note.frame;
        track.push_back(note.velocity ? 0x90 : 0x80);
        track.push_back(static_cast<unsigned char>(note.key));
        track.push_back(static_cast<unsigned char>(note.velocity));
    }
    delta(music.length - previous);
    track.insert(track.end(), {0xff,0x2f,0x00});
    std::ofstream out(path, std::ios::binary);
    out.exceptions(std::ios::badbit | std::ios::failbit);
    const unsigned char header[]{'M','T','h','d',0,0,0,6,0,0,0,1,0x5d,0xc0,'M','T','r','k'};
    out.write(reinterpret_cast<const char*>(header),sizeof(header));
    auto length=static_cast<uint32_t>(track.size());
    for(int shift:{24,16,8,0}) out.put(static_cast<char>(length>>shift));
    out.write(reinterpret_cast<const char*>(track.data()),track.size());
}

struct LevelsMeasured {
    double peak=0.;
    double rms=0.;
};

LevelsMeasured measure(const Audio& audio) {
    LevelsMeasured m;
    for (const auto& f:audio) {
        for(double v:f) {
            require(std::isfinite(v),"non-finite output");
            m.rms+=v*v;
            m.peak=std::max(m.peak,std::abs(v));
        }
    }
    m.rms=std::sqrt(m.rms/(audio.size()*2.));
    return m;
}

// Each signal is RMS-normalized over the same note battery before comparison.
double normalizedDistance(const Audio& a, const Audio& b) {
    require(a.size()==b.size(),"unequal comparison durations");
    const double ra=measure(a).rms, rb=measure(b).rms;
    require(ra>1e-6 && rb>1e-6,"silent comparison input");
    double sum=0.;
    for(size_t i=0;i<a.size();++i)
        for(int c=0;c<2;++c) {
            const double delta=a[i][c]/ra-b[i][c]/rb;
            sum+=delta*delta;
        }
    return std::sqrt(sum/(a.size()*2.));
}

// Hann-windowed average power spectrum from six short windows across the
// common note battery. Unit norm removes the overall signal gain.
std::array<double, 513> spectrum(const Audio& audio) {
    constexpr int length = 1024;
    constexpr double tau = 6.2831853071795864769;
    std::array<double, length / 2 + 1> bins{};
    std::array<double, length> hann{};
    for (int n = 0; n < length; ++n)
        hann[n] = 0.5 - 0.5 * std::cos(tau * n / (length - 1));
    for (size_t bin = 0; bin < bins.size(); ++bin) {
        const double coefficient = 2 * std::cos(tau * bin / length);
        for (int start : {512, 4096, 8192, 16384, 24576, 32768}) {
            for (int channel = 0; channel < 2; ++channel) {
                double prev = 0., older = 0.;
                for (int n = 0; n < length; ++n) {
                    const double current = audio[start + n][channel] * hann[n] + coefficient * prev - older;
                    older = prev;
                    prev = current;
                }
                bins[bin] += std::max(0., prev * prev + older * older - coefficient * prev * older);
            }
        }
        bins[bin] = std::sqrt(bins[bin]);
    }
    const double norm = std::sqrt(std::inner_product(bins.begin(), bins.end(), bins.begin(), 0.));
    require(norm > 0., "no energy in descriptor windows");
    for (auto& value : bins) value /= norm;
    return bins;
}

void writeStateFile(const std::filesystem::path& path,MemoryStream& stream) {
    std::ofstream out(path,std::ios::binary);
    out.exceptions(std::ios::badbit|std::ios::failbit);
    out.write(stream.getData(),stream.getSize());
}

void checkRejectedState(Plugin& plugin, MemoryStream& valid, std::vector<char> bytes) {
    std::array<double, controlCount> prior{};
    for (ParamID id = 0; id < prior.size(); ++id)
        prior[id] = plugin.controller->getParamNormalized(id);
    MemoryStream malformed(bytes.data(),bytes.size());
    require(plugin.component->setState(&malformed)!=kResultOk,"malformed processor state accepted");
    require(malformed.seek(0,IBStream::kIBSeekSet,nullptr)==kResultOk,"rewind malformed state");
    require(plugin.controller->setComponentState(&malformed)!=kResultOk,"malformed controller state accepted");
    for (ParamID id = 0; id < prior.size(); ++id)
        require(plugin.controller->getParamNormalized(id) == prior[id], "rejected state changed controller");
    MemoryStream after;
    require(plugin.component->getState(&after)==kResultOk && after.getSize()==valid.getSize() &&
            std::equal(valid.getData(),valid.getData()+valid.getSize(),after.getData()),
            "malformed import changed project");
}

void renderBank(const VST3::Hosting::PluginFactory& factory,const VST3::Hosting::ClassInfo& info,
                const std::filesystem::path& output) {
    require(std::filesystem::create_directories(output), "choose a fresh bank output directory");
    std::ofstream metrics(output/"metrics.tsv");
    metrics.exceptions(std::ios::badbit|std::ios::failbit);
    metrics << "program\tframes\tpeak\trms\ttail_rms_last_20ms\tshape_or_duet_coupling_ab_rms_normalized\tcoupling_ab_rms_normalized\ttopology_ab_rms_normalized\n" << std::setprecision(9);
    std::ofstream costs(output / "timing.tsv");
    costs.exceptions(std::ios::badbit | std::ios::failbit);
    costs << "program\tblocks\tp99_us\tp999_us\tmax_us\tover_budget\n";
    std::vector<Audio> probes;
    std::vector<std::array<double, 513>> spectra;
    const Score battery{rate*2,{{37,57,94,0},{rate/3,69,105,1},
                        {rate/2,57,0,0},{rate*3/4,69,0,1}},{}};

    for (int program=0;program<7;++program) {
        const double selected=program/6.;
        Plugin source(factory,info);
        source.start(block);
        MemoryStream state;
        if(program==0) {
            MemoryStream legacy(legacyDemoState.data(),legacyDemoState.size());
            source.restore(legacy);
            require(source.controller->getParamNormalized(programId)==0.,"legacy state selected different program");
        } else {
            Score edit{block,{},{{0,programId,selected}}};
            source.render(edit,block);
        }
        require(source.component->getState(&state)==kResultOk,"save bank state");
        auto prefix=output/stems[program];
        writeStateFile(prefix.string()+".rgsi",state);
        const auto presetPath = prefix.string() + ".vstpreset";
        const auto classId = FUID::fromTUID(info.ID().data());
        {
            auto outputStream = owned(FileStream::open(presetPath.c_str(), "wb"));
            require(state.seek(0, IBStream::kIBSeekSet, nullptr) == kResultOk, "rewind saved component");
            require(outputStream && PresetFile::savePreset(outputStream, classId, &state),
                    "write host-loadable program preset");
        }
        std::vector<char> bytes(state.getData(),state.getData()+state.getSize());
        require(bytes.size()>16,"new bank state too short");
        bytes.back()^=0x01;
        checkRejectedState(source,state,bytes);
        bytes.resize(9);
        checkRejectedState(source,state,bytes);
        auto render=[&](const Score& music,int partition) {
            Plugin fresh(factory,info);
            fresh.restore(state);
            require(std::abs(fresh.controller->getParamNormalized(programId)-selected)<1e-6,
                    "wrong program after state restore");
            fresh.start(partition);
            return fresh.render(music,partition);
        };
        const auto music=program==0 ? score() : factoryScore(program);
        require(source.processor->setProcessing(false) == kResultOk, "stop prepared performance");
        require(source.processor->setProcessing(true) == kResultOk, "restart prepared performance");
        const auto original = source.render(music, block);
        const auto audio=render(music,block);
        require(original == audio, "original source differs from recalled state in " + std::string(bankNames[program]));
        Plugin fileRecall(factory, info);
        auto inputStream = owned(FileStream::open(presetPath.c_str(), "rb"));
        require(inputStream && PresetFile::loadPreset(inputStream, classId, fileRecall.component,
                                                      fileRecall.controller), "reload factory preset");
        fileRecall.start(257);
        require(audio == fileRecall.render(music, 257),
                "preset recall/partition mismatch for " + std::string(bankNames[program]));
        const auto levels = measure(audio);
        const Audio tail(audio.end() - rate / 50, audio.end());
        const double tailRms = measure(tail).rms;
        require(tailRms < std::max(0.0001, levels.rms * 0.01),
                "release/FX tail remained loud in " + std::string(bankNames[program]));
        require(levels.rms>0.0008 && levels.peak<1.0,"empty or clipped performance for "+std::string(bankNames[program]));
        require(std::all_of(audio.begin(),audio.begin()+37,[](Frame f){return f==Frame{};}),
                "audio before first event");
        const auto probe=render(battery,block);
        auto compare = [&](ParamID parameter, double value) {
            auto changed = battery;
            changed.points = {{6071, parameter, value}};
            const auto altered = render(changed, block);
            require(std::equal(probe.begin(), probe.begin() + 6071, altered.begin()), "early automation");
            const double difference = normalizedDistance(probe, altered);
            require(difference > 1e-5, "no response to parameter " + std::to_string(parameter) +
                                         " in " + bankNames[program]);
            return difference;
        };
        const double couplingDifference = compare(1, .95);
        const double controlDifference = program ? compare(5, .95) : couplingDifference;
        const double topologyDifference = compare(3, program ? 1. : 0.);
        spectra.push_back(spectrum(probe));
        probes.push_back(probe);
        metrics << bankNames[program] << '\t' << audio.size() << '\t' << levels.peak << '\t'
                << levels.rms << '\t' << tailRms << '\t' << controlDifference << '\t' << couplingDifference << '\t' << topologyDifference << '\n';
        Plugin realtime(factory, info);
        realtime.restore(state);
        realtime.start(block, kRealtime);
        Score held{2 * rate, {}, {}};
        for (int i = 0; i < 8; ++i) held.notes.push_back({0, 45 + 2 * i, 96, i});
        Timing times;
        times.elapsed.reserve(held.length / block);
        realtime.render(held, block, &times);
        std::sort(times.elapsed.begin(), times.elapsed.end());
        const auto percentile = [&](double fraction) {
            return times.elapsed[static_cast<size_t>(std::ceil(times.elapsed.size() * fraction)) - 1];
        };
        const auto overruns = std::count_if(times.elapsed.begin(), times.elapsed.end(),
            [](double us) { return us > 1e6 * block / rate; });
        costs << bankNames[program] << '\t' << times.elapsed.size() << '\t' << percentile(.99)
              << '\t' << percentile(.999) << '\t' << times.elapsed.back() << '\t' << overruns << '\n';
        writeMusic(prefix.string()+".mid",music);
        if(!music.points.empty()){
            std::ofstream points(prefix.string()+"-automation.tsv");
            points.exceptions(std::ios::badbit|std::ios::failbit);
            points << "frame\tparameter\tnormalized\n";
            for(auto point:music.points)
                points << point.frame << '\t' << point.parameter << '\t' << point.value << '\n';
        }
        writeWave(prefix.string()+".wav",audio);
        std::cout << bankNames[program] << " peak " << levels.peak << " RMS " << levels.rms
                  << " normalized control A/B " << controlDifference << std::endl;
    }
    std::ofstream pairwise(output/"pairwise.tsv");
    pairwise.exceptions(std::ios::badbit|std::ios::failbit);
    pairwise << "program_a\tprogram_b\tcommon_midi_normalized_difference_rms\tnormalized_spectral_cosine\n";
    for(size_t i=0;i<probes.size();++i) {
        for(size_t j=0;j<i;++j) {
            const auto distance=normalizedDistance(probes[i],probes[j]);
            require(distance>1e-3,"indistinguishable factory programs");
            pairwise << bankNames[i] << '\t' << bankNames[j] << '\t' << distance << '\t'
                     << std::inner_product(spectra[i].begin(), spectra[i].end(), spectra[j].begin(), 0.) << '\n';
        }
    }
}

void customPresetTest(const VST3::Hosting::PluginFactory& factory,
                      const VST3::Hosting::ClassInfo& info,
                      const std::filesystem::path& originalPath,
                      const std::filesystem::path& editedPath) {
    // Import through Steinberg's preset reader, including the processor class
    // ID check and both sides of component/controller state restoration.
    const Score notes{2 * rate, {{37, 52, 100, 0}, {1031, 67, 94, 1},
                                {rate / 2, 52, 0, 0}, {rate, 67, 0, 1}}, {}};
    auto recall = [&](const std::filesystem::path& path) {
        Plugin loaded(factory, info);
        auto stream = owned(FileStream::open(path.string().c_str(), "rb"));
        const auto id = FUID::fromTUID(info.ID().data());
        require(stream && PresetFile::loadPreset(stream, id, loaded.component, loaded.controller),
                "SDK preset import failed for " + path.string());
        constexpr double customSlot = 1. / 6.;
        require(std::abs(loaded.controller->getParamNormalized(programId) - customSlot) < 1e-6,
                "test fixture must select its embedded ecosystem");
        loaded.start(block);
        const auto first = loaded.render(notes, block);
        require(measure(first).rms > 0.0001, "imported preset is silent");
        MemoryStream saved;
        require(loaded.component->getState(&saved) == kResultOk && saved.getSize() > 188 &&
                saved.getData()[4] == 3, "custom project did not retain a v3 state");
        std::vector<char> damaged(saved.getData(), saved.getData() + saved.getSize());
        damaged.at(8) ^= 0x20;
        checkRejectedState(loaded, saved, damaged);

        Plugin reopened(factory, info);
        reopened.restore(saved);
        reopened.start(257);
        require(first == reopened.render(notes, 257), "custom project reopen mismatch");

        // Host selects a stock program while the embedded ecosystem remains in
        // the slot. Saving this choice must preserve the user's embedded graph.
        const double stockSlot = 5. / 6.;
        reopened.render(Score{1024, {}, {{0, programId, stockSlot}}}, 257);
        MemoryStream switched;
        require(reopened.component->getState(&switched) == kResultOk &&
                saved.getSize() == switched.getSize() && switched.getData()[4] == 3,
                "stock program selection discarded custom project");
        Plugin returned(factory, info);
        returned.restore(switched);
        require(std::abs(returned.controller->getParamNormalized(programId) - stockSlot) < 1e-6,
                "stock program choice was not preserved");
        returned.start(block);
        returned.render(Score{1024, {}, {{0, programId, customSlot}}}, block);
        require(returned.processor->setProcessing(false) == kResultOk, "stop after program change");
        require(returned.processor->setProcessing(true) == kResultOk, "restart after program change");
        require(first == returned.render(notes, block), "embedded program lost after switching and recall");
        std::cout << path.filename() << " SDK preset, " << saved.getSize()
                  << " v3 state bytes, identical recall and bank round trip" << std::endl;
        return first;
    };
    // Exercise the same controller-to-processor message as native adoption.
    // SDK preset/state recall above intentionally restarts from a cold engine.
    auto componentState = [&](const std::filesystem::path& path) {
        Plugin source(factory, info);
        auto stream = owned(FileStream::open(path.string().c_str(), "rb"));
        require(stream && PresetFile::loadPreset(stream, FUID::fromTUID(info.ID().data()),
                                                  source.component, source.controller), "read adoption fixture");
        MemoryStream saved;
        require(source.component->getState(&saved) == kResultOk, "capture adoption state");
        return std::vector<char>(saved.getData(), saved.getData() + saved.getSize());
    };
    {
        const auto parent = componentState(originalPath);
        const auto child = componentState(editedPath);
        Plugin live(factory, info), reference(factory, info), expected(factory, info);
        MemoryStream initial(const_cast<char*>(parent.data()), parent.size());
        live.restore(initial);
        reference.restore(initial);
        expected.restore(initial);
        live.start(block, kRealtime);
        reference.start(block, kRealtime);
        expected.start(block, kRealtime);
        Score eight{12000, {}, {}};
        for (int i = 0; i < 8; ++i) eight.notes.push_back({0, 43 + i*3, 110, i});
        require(live.render(eight,block) == reference.render(eight,block), "initial live performance mismatch");
        expected.render(eight,block);
        auto adopt = [&](Plugin& target, const std::vector<char>& state) {
            auto connection = U::cast<IConnectionPoint>(target.component);
            require(bool(connection), "no connection point");
            auto msg = owned(new HostMessage());
            msg->setMessageID("Genesis.Adopt");
            require(msg->getAttributes()->setBinary("state", state.data(), static_cast<uint32>(state.size()))
                       == kResultOk, "attach adoption state");
            return connection->notify(msg);
        };
        require(adopt(live,child)==kResultOk && adopt(expected,child)==kResultOk, "live adoption refused");
        Timing transition;
        const auto during=live.render(Score{64,{},{}},64,&transition);
        expected.render(Score{64,{},{}},64);
        const auto old=reference.render(Score{64,{},{}},64);
        for (int channel=0;channel<2;++channel)
            require(std::abs(old.front()[channel]-during.front()[channel])<2.01/384.0,
                    "live adoption discontinuity at first sample");
        // Supersede one unconsumed restore while the first is still fading.
        require(adopt(live,parent)==kResultOk && adopt(live,child)==kResultOk && adopt(live,parent)==kResultOk &&
                adopt(expected,parent)==kResultOk,
                "sequential queued restore failed");
        std::vector<char> invalid=parent;
        invalid.front()^=0x40;
        require(adopt(live,invalid)!=kResultOk,"invalid live replacement accepted");
        const auto migrated=live.render(Score{4096,{},{}},block,&transition);
        require(migrated == expected.render(Score{4096,{},{}},block), "superseded request affected playback");
        const Audio held(migrated.end()-1024,migrated.end());
        require(measure(held).rms>1e-5,"sustained notes did not survive adoption");
        MemoryStream winner;
        require(live.component->getState(&winner)==kResultOk &&
                winner.getSize()==static_cast<TSize>(parent.size()) &&
                std::equal(parent.begin(),parent.end(),winner.getData()), "latest queued decision lost");
        Score release{14*rate,{},{}};
        for(int i=0;i<8;++i) release.notes.push_back({0,43+i*3,0,i});
        auto tail=live.render(release,block);
        require(std::all_of(tail.end()-1024,tail.end(),[](auto f){return f==Frame{};}),
                "migrated note IDs did not release");
        std::cout<<"Live adoption: eight held IDs, bounded crossfade and latest-wins, corrupt replacement "
                   "rejected, post-fade held RMS "<<measure(held).rms
                 <<", max callback "<<*std::max_element(transition.elapsed.begin(),transition.elapsed.end())
                 <<" us wall / "<<transition.maxCpu<<" us thread CPU"<<std::endl;
    }
    const auto original = recall(originalPath);
    const auto edited = recall(editedPath);
    const double difference = normalizedDistance(original, edited);
    require(difference > 1e-4, "edited custom ecosystem did not change the level-matched performance");
    std::cout << "Custom ecosystem A/B RMS-normalized difference " << difference << std::endl;
}

// Test-host reader for the distributed type-0 performance tracks. At
// 24,000 PPQ / 120 BPM each tick maps to exactly one sample at 48 kHz.
Score readPerformance(const std::filesystem::path& path, IMidiMapping& mapping) {
    std::ifstream file(path, std::ios::binary);
    require(file.good() && std::filesystem::file_size(path) <= 1024 * 1024, "invalid MIDI file");
    auto byte = [&]() -> unsigned {
        int result = file.get();
        require(result >= 0, "truncated MIDI track");
        return static_cast<unsigned>(result);
    };
    auto word = [&](int count) {
        unsigned result = 0;
        while (count--) result = (result << 8) | byte();
        return result;
    };
    auto variable = [&]() {
        unsigned value = 0;
        for (int i = 0; i < 4; ++i) {
            auto b = byte();
            value = (value << 7) | (b & 127);
            if (b < 128) return value;
        }
        throw std::runtime_error("invalid MIDI variable length");
    };
    require(word(4) == 0x4d546864 && word(4) == 6 && word(2) == 0 && word(2) == 1 &&
            word(2) == 24000 && word(4) == 0x4d54726b, "expected single-track performance at 24,000 PPQ");
    require(word(4) == std::filesystem::file_size(path) - 22, "MIDI track size mismatch");
    Score score{};
    int frame = 0;
    for (;;) {
        auto delta = variable();
        require(delta <= static_cast<unsigned>(rate * 120 - frame), "score exceeds two minutes");
        frame += static_cast<int>(delta);
        auto status = byte();
        if (status == 0xff) {
            auto kind = byte();
            auto length = variable();
            if (kind == 0x2f) {
                require(length == 0 && file.peek() == EOF, "misplaced MIDI end marker");
                score.length = frame;
                break;
            }
            if (kind == 0x51) {
                require(length == 3 && word(3) == 500000, "expected 120 BPM");
            } else {
                file.ignore(length);
                require(file.good(), "truncated MIDI metadata");
            }
            continue;
        }
        auto first = byte();
        auto second = byte();
        require(first < 128 && second < 128, "invalid MIDI data byte");
        if (status == 0x90 || status == 0x80) {
            int key = static_cast<int>(first);
            score.notes.push_back({frame, key, status == 0x80 ? 0 : static_cast<int>(second), key});
        } else {
            const bool bend = status == 0xe0;
            require(bend || (status == 0xb0 && first == 64), "unsupported performance message");
            ParamID parameter{};
            require(mapping.getMidiControllerAssignment(0, 0, bend ? kPitchBend : kCtrlSustainOnOff,
                                                        parameter) == kResultOk, "missing MIDI mapping");
            const double value = bend ? (first + 128 * second) / 16383. : second / 127.;
            score.points.push_back({frame, parameter, value});
        }
    }
    require(score.length > 0 && !score.notes.empty() && !score.points.empty(), "empty performance");
    return score;
}

void renderPerformance(const VST3::Hosting::PluginFactory& factory,
                       const VST3::Hosting::ClassInfo& info, const std::filesystem::path& preset,
                       const std::filesystem::path& song, const std::filesystem::path& output) {
    Timing timing;
    auto render = [&](int partition, Timing* metrics) {
        Plugin loaded(factory, info);
        auto stream = owned(FileStream::open(preset.string().c_str(), "rb"));
        require(stream && PresetFile::loadPreset(stream, FUID::fromTUID(info.ID().data()),
                                                loaded.component, loaded.controller), "cannot open performance preset");
        const auto mapping = U::cast<IMidiMapping>(loaded.controller);
        require(bool(mapping), "missing MIDI mapping interface");
        const auto music = readPerformance(song, *mapping);
        loaded.start(partition);
        return loaded.render(music, partition, metrics);
    };
    const auto bounce = render(128, &timing);
    require(bounce == render(257, nullptr), "preset reopen or block partition changed performance");
    const auto level = measure(bounce);
    require(level.peak < 1. && level.rms > 0.001, "invalid performance level");
    writeWave(output, bounce);
    std::sort(timing.elapsed.begin(), timing.elapsed.end());
    const auto p99 = timing.elapsed[static_cast<size_t>(std::ceil(timing.elapsed.size() * .99)) - 1];
    std::cout << song.filename() << " frames " << bounce.size() << " peak " << level.peak
              << " rms " << level.rms << " identical at 128/257, offline 128-frame process p99_us " << p99
              << " max_us " << timing.elapsed.back() << std::endl;
}

void test(const std::string& bundle, const std::filesystem::path& destination, bool soak, bool bank,
          const std::filesystem::path& editedPreset = {}, const std::filesystem::path& outputWave = {}) {
    auto host = owned(new HostApplication);
    PluginContextFactory::instance().setPluginContext(host);
    std::string error;
    auto module = VST3::Hosting::Module::create(bundle, error);
    require(module != nullptr, error);
    const auto& factory = module->getFactory();
    factory.setHostContext(host);
    const auto classes = factory.classInfos();
    const auto found = std::find_if(classes.begin(), classes.end(), [](const auto& item) {
        return item.category() == kVstAudioEffectClass;
    });
    require(found != classes.end(), "no audio processor exported");

    if (!outputWave.empty()) {
        renderPerformance(factory, *found, destination, editedPreset, outputWave);
        return;
    }
    if (!editedPreset.empty()) {
        customPresetTest(factory, *found, destination, editedPreset);
        return;
    }
    if (bank) {
        renderBank(factory, *found, destination);
        return;
    }

    // Save a fresh program with non-default controls, through the
    // same processor queues a DAW would use for hardware/UI automation.
    const std::array<double, 4> initial{0.48, 0.69, 0.61, 1.0};
    MemoryStream state;
    const auto music = score();
    Audio original;
    {
        Plugin source(factory, *found);
        source.start(block);
        Score edit{block, {}, {}};
        for (ParamID id = 0; id < initial.size(); ++id)
            edit.points.push_back({7, id, initial[id]});
        source.render(edit, block);
        require(source.component->getState(&state) == kResultOk && state.getSize() > 0, "save state");
        // A host can hand a truncated chunk to a newer plug-in. Fail closed
        // and preserve the prior project, including its artist-edited controls.
        MemoryStream truncated(state.getData(), state.getSize() - 1);
        require(source.component->setState(&truncated) != kResultOk, "truncated state accepted");
        MemoryStream preserved;
        require(source.component->getState(&preserved) == kResultOk &&
                preserved.getSize() == state.getSize() &&
                std::equal(state.getData(), state.getData() + state.getSize(), preserved.getData()),
                "rejected state changed project");
        // A real host mirrors its automation to the controller on the UI
        // thread. Our step encoder reads these values at transport start.
        for (ParamID id = 0; id < initial.size(); ++id)
            require(source.controller->setParamNormalized(id, initial[id]) == kResultOk,
                    "mirror automation in controller");
        require(source.processor->setProcessing(false) == kResultOk, "stop transport");
        require(source.processor->setProcessing(true) == kResultOk, "restart transport");
        original = source.render(music, block);
    }
    auto bounce = [&](const Score& input, int partition) {
        Plugin reopened(factory, *found);
        reopened.restore(state);
        for (ParamID id = 0; id < initial.size(); ++id)
            require(std::abs(reopened.controller->getParamNormalized(id) - initial[id]) < 1e-6,
                    "saved control differs after restore");
        reopened.start(partition);
        return reopened.render(input, partition);
    };

    const Frame silence{};
    const auto full = bounce(music, block);
    require(original == full, "project reopen did not reproduce original performance");
    require(full == bounce(music, 512), "reopened render differed across block partitions");
    require(std::all_of(full.begin(), full.begin() + 37, [&](Frame f) { return f == silence; }),
            "sound before first MIDI event");
    require(std::all_of(full.end() - 1024, full.end(), [&](Frame f) { return f == silence; }),
            "stuck note after release");
    double energy = 0.0, peak = 0.0;
    for (auto frame : full) {
        for (double value : frame) {
            energy += value * value;
            peak = std::max(peak, std::abs(value));
        }
    }
    double rms = std::sqrt(energy / (2 * full.size()));
    require(rms > 0.005 && peak < 1.0, "invalid level for reference program");

    // A/B isolates coupling: same program, notes, blend, output and seed.
    // Exact prefix equality also detects block-early application of automation.
    Score probe{rate / 2, {{0, 57, 102, 9},{23, 64, 96, 11}}, {}};
    const auto baseline = bounce(probe, block);
    constexpr int change = 6071;
    auto compare = [&](ParamID parameter) {
        probe.points = {{change, parameter, 0.0}};
        const auto altered = bounce(probe, block);
        require(std::equal(baseline.begin(), baseline.begin() + change, altered.begin()),
                "automation changed samples before its offset");
        double difference = 0.0;
        for (int i = change; i < probe.length; ++i)
            for (int c = 0; c < 2; ++c) difference += std::pow(altered[i][c] - baseline[i][c], 2);
        difference = std::sqrt(difference / (2 * (probe.length - change)));
        require(difference > 1e-4, "no audible A/B difference for control " + std::to_string(parameter));
        return difference;
    };
    const double couplingDifference = compare(1);
    const double topologyDifference = compare(3);
    Plugin pedal(factory, *found);
    pedal.restore(state);
    auto midiMapping = U::cast<IMidiMapping>(pedal.controller);
    ParamID damper{};
    require(midiMapping && midiMapping->getMidiControllerAssignment(0, 0, 64, damper) == kResultOk,
            "controller lacks sustain pedal mapping");
    pedal.start(block);
    const Score pedalPhrase{rate, {{0, 69, 100, 7}, {3000, 69, 0, 7}},
                            {{2048, damper, 1.0}, {27000, damper, 0.0}}};
    const auto sustained = pedal.render(pedalPhrase, block);
    require(std::any_of(sustained.begin() + 20000, sustained.begin() + 24000,
                        [](Frame f) { return std::abs(f[0]) > 1e-3; }),
            "damper pedal failed to hold the note");
    require(std::all_of(sustained.end() - 1024, sustained.end(), [&](Frame f) { return f == silence; }),
            "damper pedal release left an active note");
    // Exercise the real-time SDK path without an audio driver. Report every
    // block; an overloaded test machine remains visible in the measurements.
    Plugin stress(factory, *found);
    stress.restore(state);
    stress.start(block, kRealtime);
    Score held{4 * rate, {}, {}};
    for (int i = 0; i < 8; ++i) held.notes.push_back({0, 45 + 2 * i, 96, i});
    Timing timing;
    auto& durations = timing.elapsed;
    const int passes = soak ? 450 : 1; // Four seconds of signal per pass.
    durations.reserve(static_cast<size_t>(passes) * held.length / block);
    for (int pass = 0; pass < passes; ++pass) {
        stress.render(held, block, &timing, static_cast<int64>(pass) * held.length);
        held.notes.clear(); // Keep the original eight notes sounding.
    }
    const auto afterSeek = stress.render(Score{block, {}, {}}, block, nullptr, 67);
    require(std::all_of(afterSeek.begin(), afterSeek.end(), [&](Frame f) { return f == silence; }),
            "voices survived backward transport seek");
    std::sort(durations.begin(), durations.end());
    const auto quantile = [&](double rank) {
        return durations[static_cast<std::size_t>(std::ceil(rank * durations.size())) - 1];
    };
    auto misses = std::count_if(durations.begin(), durations.end(),
                                [](double us) { return us > 1e6 * block / rate; });
    std::cout << "SDK kRealtime, eight held notes, 48 kHz/128, " << durations.size()
              << " in-memory blocks: p99 " << quantile(.99) << " us, p99.9 " << quantile(.999)
              << " us, max " << durations.back() << " us, over budget " << misses << '\n';
#ifdef __linux__
    std::cout << "Calling-thread CPU incl. timer overhead: max " << timing.maxCpu
              << " us, over budget " << timing.cpuOverBudget << '\n';
#endif
    writeWave(destination, full);
    std::cout << found->name() << " | " << full.size() << " stereo frames, peak " << peak
              << ", RMS " << rms << ", coupling A/B difference RMS " << couplingDifference
              << ", topology A/B difference RMS " << topologyDifference << ", state " << state.getSize() << " bytes, identical bounces at 128/512 samples\n";
}
}

int main(int argc, char** argv) {
    try {
        const bool soak = argc == 4 && std::string(argv[3]) == "--soak";
        const bool bank = argc == 4 && std::string(argv[2]) == "--factory-bank";
        const bool custom = argc == 5 && std::string(argv[2]) == "--compare-presets";
        const bool performance = argc == 6 && std::string(argv[2]) == "--performance";
        require(argc == 3 || soak || bank || custom || performance,
                "usage: genesis-host-test BUNDLE NEW_DEMO.wav [--soak] | BUNDLE --factory-bank NEW_DIRECTORY | BUNDLE --compare-presets ORIGINAL.vstpreset EDIT.vstpreset | BUNDLE --performance PATCH.vstpreset TRACK.mid NEW.wav");
        test(argv[1], bank || custom || performance ? argv[3] : argv[2], soak, bank,
             custom || performance ? argv[4] : "", performance ? argv[5] : "");
        return 0;
    } catch (const std::exception& e) {
        std::cerr << "genesis-host-test: " << e.what() << '\n';
        return 1;
    }
}
