#include "editor.h"
#include "engine.h"
#include "inspector.h"
#include "program_state.h"
#include "public.sdk/source/vst/vstguieditor.h"
#include "pluginterfaces/gui/iplugviewcontentscalesupport.h"
#include "vstgui/lib/cgraphicspath.h"
#include "vstgui/lib/cfileselector.h"
#include <filesystem>
#include <fstream>
#include "vstgui/lib/events.h"

#if SMTG_OS_LINUX
#include "public.sdk/source/vst/vstgui_linux_runloop_support.h"
#include "vstgui/lib/platform/platform_x11.h"
#include "vstgui/lib/platform/linux/linuxfactory.h"
#include <cstring>
#endif

#include <algorithm>
#include <array>
#include <chrono>
#include <cmath>
#include <cstdio>
#include <vector>

namespace {
using namespace VSTGUI;
using Steinberg::Vst::EditController;
using Steinberg::kResultOk;
using Clock = std::chrono::steady_clock;

constexpr int width = 1040;
constexpr int height = 672;
constexpr double tau = 6.283185307179586;
constexpr CColor chassis {26, 29, 30};
constexpr CColor panel {33, 37, 38};
constexpr CColor warm {239, 188, 140};
constexpr CColor screen {17, 21, 22};
constexpr CColor edge {61, 67, 66};
constexpr CColor rule {49, 55, 55};
constexpr CColor ink {239, 240, 229};
constexpr CColor muted {163, 171, 163};
constexpr CColor acid {206, 240, 111};
constexpr CColor lilac {185, 166, 246};
struct Program {
    const char* name;
    const char* family;
    const char* foundation;
    const char* partner;
    const char* shape;
};
constexpr std::array<Program, 7> programs {{
    {"Duet", "Coupled oscillators", "Phase modulation", "Ring modulation", ""},
    {"Alloy Strike", "Metal percussion", "Modal resonator", "Feedback FM", "Decay colour"},
    {"Grain Veil", "Granular texture", "Granular", "Wavefold", "Grain length"},
    {"Rift Bass", "Chaotic bass", "Chaos", "Feedback FM", "Chaos depth"},
    {"Feedback Bloom", "Resonant drone", "Feedback FM", "Modal resonator", "Feedback index"},
    {"Prism Lead", "Inharmonic lead", "Spectral", "Phase distortion", "Partial spread"},
    {"Tidal Choir", "Living pad", "Wavefold", "Granular + spectral", "Wave shape"},
}};
constexpr Program customSpecies {"Custom", "Project ecosystem", "Embedded organisms", "recipient organism", "Colour"};

constexpr std::array<const char*, 22> names {
    "Blend", "Coupling", "Output", "Variation", "Program", "Shape", "Attack", "Decay",
    "Sustain", "Release", "Cutoff", "Resonance", "Rate", "Depth", "Drive", "Space",
    "Source", "Destination", "Amount", "Tune", "Bend", "Glide",
};
int program(EditController& controller) {
    return std::clamp(static_cast<int>(std::lround(controller.getParamNormalized(4) * 6.)), 0, 6);
}
// VSTGUI draw coordinates are in the parent view's coordinate system.
void fill(CDrawContext* ctx, CRect rect, CColor color) {
    ctx->setFillColor(color);
    ctx->drawRect(rect, kDrawFilled);
}

void line(CDrawContext* ctx, CPoint from, CPoint to, CColor color, double weight = 1.) {
    ctx->setFrameColor(color);
    ctx->setLineWidth(weight);
    ctx->drawLine(from, to);
}

void disc(CDrawContext* ctx, double x, double y, double radius, CColor color) {
    ctx->setFillColor(color);
    ctx->drawEllipse({x - radius, y - radius, x + radius, y + radius}, kDrawFilled);
}

void text(CDrawContext* ctx, CRect rect, const char* value, double size, CColor color,
          CHoriTxtAlign align = kLeftText, int style = kNormalFace) {
    ctx->setFont(kSystemFont, size, style);
    ctx->setFontColor(color);
    ctx->drawString(value, rect, align, true);
}

void heading(CDrawContext* ctx, CRect area, const char* label, CColor mark) {
    fill(ctx, area, panel);
    fill(ctx, {area.left, area.top, area.left + 3, area.top + 20}, mark);
    text(ctx, {area.left + 12, area.top + 1, area.right, area.top + 21}, label, 11., muted,
         kLeftText, kBoldFace);
}

struct ControlSpec {
    unsigned id;
    const char* label;
    CColor color;
    bool slider;
};

class ParameterDial final : public CView {
public:
    ParameterDial(CRect bounds, ControlSpec spec, EditController& controller)
        : CView(bounds), spec(spec), controller(controller),
          value(controller.getParamNormalized(spec.id)), family(program(controller)) {
        setWantsFocus(true);
        setWantsIdle(true);
    }
    ~ParameterDial() noexcept override { finishGesture(); }

    void onIdle() override {
        const double current = controller.getParamNormalized(spec.id);
        const bool custom = spec.id == 5 && genesisHasCustomProgram(&controller);
        const int nextFamily = program(controller);
        if (current != value || nextFamily != family || useCustom != custom) {
            value = current;
            useCustom = custom;
            family = nextFamily;
            invalid();
        }
    }

    void draw(CDrawContext* ctx) override {
        ctx->setDrawMode(kAntiAliasing | kNonIntegralMode);
        const auto b = getViewSize();
        const auto x = b.left + 22., y = b.top + 26.;
        const auto title = spec.id == 5 ? (family == 1 && useCustom ? customSpecies.shape : programs[family].shape) : spec.label;
        char amount[48];
        if (spec.id == 2 && value == 0.)
            std::snprintf(amount, sizeof(amount), "Mute");
        else if (spec.id == 2)
            std::snprintf(amount, sizeof(amount), "%+.1f dB", 20. * std::log10(value / .75));
        else if (spec.id == 19 || spec.id == 20)
            std::snprintf(amount, sizeof(amount), "%+.1f st", (value * 2. - 1.) * (spec.id == 19 ? 12. : 2.));
        else if (spec.id == 21)
            std::snprintf(amount, sizeof(amount), "%.0f ms", value * value * 750.);
        else if (spec.id == 18)
            std::snprintf(amount, sizeof(amount), "%+.0f %%", (value * 2. - 1.) * 100.);
        else
            std::snprintf(amount, sizeof(amount), "%.0f %%", value * 100.);
        if (spec.slider) {
            text(ctx, {b.left, b.top, b.right, b.top + 21}, title, 13, ink);
            text(ctx, {b.left, b.top, b.right, b.top + 21}, amount, 12, spec.color, kRightText);
            const auto yTrack = b.top + 33;
            fill(ctx, {b.left, yTrack - 2, b.right, yTrack + 2}, edge);
            const auto tip = b.left + value * (b.getWidth() - 4) + 2;
            fill(ctx, {b.left, yTrack - 2, tip, yTrack + 2}, spec.color);
            fill(ctx, {tip - 2, yTrack - 6, tip + 2, yTrack + 6}, ink);
        } else {
            const auto position = [x, y](double n, double radius) {
                const double angle = tau * (.375 + n * .75);
                return CPoint{x + std::cos(angle) * radius, y + std::sin(angle) * radius};
            };
            for (int i = 0; i <= 24; ++i) {
                const auto n = i / 24.;
                line(ctx, position(n, 17.), position(n, i % 6 == 0 ? 22. : 20.),
                     n <= value ? spec.color : edge, 1.5);
            }
            disc(ctx, x, y + 1., 15.5, screen);
            disc(ctx, x, y, 15., {76, 82, 79});
            disc(ctx, x, y, 14., {46, 51, 51});
            line(ctx, position(value, 7.), position(value, 14.), spec.color, 2.4);
            text(ctx, {b.left + 50, b.top + 4, b.right, b.top + 24}, title, 13, ink);
            text(ctx, {b.left + 50, b.top + 25, b.right, b.top + 45}, amount, 13, spec.color);
        }
        setDirty(false);
    }

    void onMouseDownEvent(MouseDownEvent& event) override {
        if (!event.buttonState.isLeft()) return;
        getFrame()->setFocusView(this);
        startGesture();
        if (event.clickCount >= 2) {
            const auto* p = controller.getParameterObject(spec.id);
            if (p) setValue(p->getInfo().defaultNormalizedValue);
            finishGesture();
            event.ignoreFollowUpMoveAndUpEvents(true);
        } else {
            last = event.mousePosition;
        }
        event.consumed = true;
    }
    void onMouseMoveEvent(MouseMoveEvent& event) override {
        if (!editing) return;
        const auto now = event.mousePosition;
        const double delta = spec.slider ? now.x - last.x : last.y - now.y;
        const double range = spec.slider ? getWidth() : 150.;
        setValue(value + delta / (range * (event.modifiers.has(ModifierKey::Shift) ? 10. : 1.)));
        last = now;
        event.consumed = true;
    }
    void onMouseUpEvent(MouseUpEvent& event) override {
        if (editing) { finishGesture(); event.consumed = true; }
    }
    void onMouseCancelEvent(MouseCancelEvent& event) override {
        if (editing) { finishGesture(); event.consumed = true; }
    }
    void onMouseWheelEvent(MouseWheelEvent& event) override {
        if (event.deltaY == 0. || editing) return;
        nudge(event.deltaY * (event.modifiers.has(ModifierKey::Shift) ? .001 : .02));
        event.consumed = true;
    }
    void onKeyboardEvent(KeyboardEvent& event) override {
        if (event.type != EventType::KeyDown || editing) return;
        const double step = event.modifiers.has(ModifierKey::Shift) ? .001 : .01;
        switch (event.virt) {
        case VirtualKey::Left: case VirtualKey::Down: nudge(-step); break;
        case VirtualKey::Right: case VirtualKey::Up: nudge(step); break;
        case VirtualKey::Home: nudge(-1.); break;
        case VirtualKey::End: nudge(1.); break;
        default: return;
        }
        event.consumed = true;
    }
private:
    void startGesture() {
        if (!editing) {
            value = controller.getParamNormalized(spec.id);
            controller.beginEdit(spec.id);
            editing = true;
        }
    }
    void setValue(double next) {
        next = std::clamp(next, 0., 1.);
        if (value == next) return;
        controller.setParamNormalized(spec.id, next);
        controller.performEdit(spec.id, next);
        value = next;
        invalid();
    }
    void finishGesture() {
        if (editing) { controller.endEdit(spec.id); editing = false; }
    }
    void nudge(double step) {
        startGesture();
        setValue(value + step);
        finishGesture();
    }

    ControlSpec spec;
    EditController& controller;
    double value;
    CPoint last {};
    int family {};
    bool useCustom {};
    bool editing {};
};

constexpr std::array<const char*, 4> sources {"LFO", "Velocity", "Amp follower", "Ecosystem"};
constexpr std::array<const char*, 4> destinations {"Colour", "Coupling", "Filter", "Stereo"};

class Choice final : public CView {
public:
    Choice(CRect box, unsigned id, int count, EditController& controller)
        : CView(box), id(id), count(count), controller(controller), current(read()) {
        setWantsFocus(true);
        setWantsIdle(true);
    }

    void onIdle() override {
        const bool custom = id == 4 && genesisHasCustomProgram(&controller);
        if (current != read() || useCustom != custom) { current = read(); useCustom = custom; invalid(); }
    }
    void draw(CDrawContext* ctx) override {
        const CRect b = getViewSize();
        ctx->setDrawMode(kAntiAliasing | kNonIntegralMode);
        if (id == 4) {
            const auto row = b.getHeight() / count;
            for (int i = 0; i < count; ++i) {
                const double y = b.top + row * i;
                const bool on = current == i;
                const auto& patch = i == 1 && useCustom ? customSpecies : programs[i];
                fill(ctx, {b.left, y, b.right, y + row - 1}, on ? acid : panel);
                if (!on) line(ctx, {b.left + 10, y + row - 1}, {b.right - 9, y + row - 1}, rule);
                text(ctx, {b.left + 13, y + 5, b.right - 13, y + 29}, patch.name,
                     15., on ? screen : ink, kLeftText, kBoldFace);
                text(ctx, {b.left + 13, y + 28, b.right - 13, y + 49}, patch.family,
                     12., on ? CColor{54, 69, 39} : muted);
                if (on) {
                    line(ctx, {b.right-19,y+20},{b.right-14,y+25},screen,1.7);
                    line(ctx, {b.right-14,y+25},{b.right-19,y+30},screen,1.7);
                }
            }
        } else if (id == 3) {
            const auto mid = (b.left + b.right) * .5;
            fill(ctx, b, edge);
            fill(ctx, {b.left + 1, b.top + 1, b.right - 1, b.bottom - 1}, screen);
            const CRect a {b.left + 3, b.top + 3, mid, b.bottom - 3};
            const CRect v {mid, b.top + 3, b.right - 3, b.bottom - 3};
            fill(ctx, current ? v : a, current ? lilac : acid);
            text(ctx, a, "Parent", 13., current ? muted : screen, kCenterText, kBoldFace);
            text(ctx, v, "Offspring", 13., current ? screen : muted, kCenterText, kBoldFace);
        } else {
            const auto& options = id == 16 ? sources : destinations;
            text(ctx, {b.left, b.top, b.right, b.top + 16}, names[id], 12, muted);
            fill(ctx, {b.left, b.top + 20, b.right, b.bottom}, screen);
            text(ctx, {b.left + 3, b.top + 20, b.left + 24, b.bottom}, "‹", 17, muted, kCenterText);
            text(ctx, {b.right - 24, b.top + 20, b.right - 3, b.bottom}, "›", 17, muted, kCenterText);
            text(ctx, {b.left + 25, b.top + 20, b.right - 25, b.bottom}, options[current], 14, ink, kCenterText);
        }
        setDirty(false);
    }
    void onMouseDownEvent(MouseDownEvent& event) override {
        if (!event.buttonState.isLeft()) return;
        getFrame()->setFocusView(this);
        auto b = getViewSize();
        if (id == 4) select(static_cast<int>((event.mousePosition.y - b.top) * count / b.getHeight()));
        else if (id == 3) select(event.mousePosition.x >= b.getCenter().x ? 1 : 0);
        else select((current + (event.mousePosition.x < b.getCenter().x ? count - 1 : 1)) % count);
        event.consumed = true;
        event.ignoreFollowUpMoveAndUpEvents(true);
    }
    void onKeyboardEvent(KeyboardEvent& event) override {
        if (event.type != EventType::KeyDown) return;
        switch (event.virt) {
        case VirtualKey::Home: select(0); break;
        case VirtualKey::End: select(count - 1); break;
        case VirtualKey::Left: case VirtualKey::Up: select(current - 1); break;
        case VirtualKey::Right: case VirtualKey::Down: select(current + 1); break;
        default: return;
        }
        event.consumed = true;
    }
private:
    int read() const {
        return std::clamp(static_cast<int>(std::lround(controller.getParamNormalized(id) * (count - 1))), 0, count - 1);
    }
    void select(int n) {
        n = std::clamp(n, 0, count - 1);
        if (read() == n) return;
        const double v = double(n) / (count - 1);
        controller.beginEdit(id);
        controller.setParamNormalized(id, v);
        controller.performEdit(id, v);
        controller.endEdit(id);
        current = n;
        invalid();
    }
    unsigned id;
    int count;
    EditController& controller;
    int current;
    bool useCustom {};
};
// Holding a voice audition performs an ordinary host blend gesture. Releasing
// it restores the exact mix from before the audition, including on view close.
class VoiceAudition final : public CView {
public:
    VoiceAudition(CRect box, bool foundation, EditController& ctl)
        : CView(box), foundation(foundation), ctl(ctl) {
        setWantsFocus(true);
        setWantsIdle(true);
        onIdle();
    }
    ~VoiceAudition() noexcept override { releaseAudition(); }
    void looseFocus() override { releaseAudition(); }
    void onIdle() override {
        const int next = program(ctl);
        const bool imported = next == 1 && genesisHasCustomProgram(&ctl);
        const bool offspring = ctl.getParamNormalized(3) >= .5;
        if (next != selected || imported != custom || offspring != child) {
            selected = next; custom = imported; child = offspring;
            invalid();
        }
    }
    void draw(CDrawContext* ctx) override {
        const auto b = getViewSize();
        const auto& patch = custom ? customSpecies : programs[selected];
        fill(ctx,b,held ? (foundation ? acid : lilac) : panel);
        const auto fg = held ? screen : (foundation ? acid : lilac);
        const auto c = b.getCenter();
        ctx->setFillColor(fg);
        ctx->drawPolygon({{b.left+10,c.y-4},{b.left+10,c.y+4},{b.left+16,c.y}},kDrawFilled);
        const char* name = foundation ? patch.foundation : patch.partner;
        if (custom) name = foundation ? "Foundation" : "Partners";
        if (child && !foundation) name = selected == 6 ? "Offspring + partner" : "Offspring";
        text(ctx,{b.left+23,b.top,b.right-2,b.bottom},name,13.,fg);
        setDirty(false);
    }
    void onMouseDownEvent(MouseDownEvent& e) override {
        if (!e.buttonState.isLeft()) return;
        getFrame()->setFocusView(this);
        audition(); e.consumed = true;
    }
    void onMouseUpEvent(MouseUpEvent& e) override { releaseAudition(); e.consumed=true; }
    void onMouseCancelEvent(MouseCancelEvent& e) override { releaseAudition(); e.consumed=true; }
    void onWindowActivate(bool active) override { if (!active) releaseAudition(); }
    void onKeyboardEvent(KeyboardEvent& e) override {
        if (e.character != U' ') return;
        if (e.type == EventType::KeyDown) audition();
        else if (e.type == EventType::KeyUp) releaseAudition();
        e.consumed = true;
    }
private:
    void audition() {
        if (held) return;
        held = true;
        restore = ctl.getParamNormalized(0);
        ctl.beginEdit(0);
        change(foundation ? 0. : 1.);
        invalid();
    }
    void releaseAudition() {
        if (!held) return;
        change(restore);
        ctl.endEdit(0);
        held = false;
        if (getFrame()) invalid();
    }
    void change(double v) { ctl.setParamNormalized(0,v); ctl.performEdit(0,v); }
    bool foundation;
    EditController& ctl;
    int selected {-1};
    bool custom {}, child {}, held {};
    double restore {};
};

// Refresh a separate A4 probe after gestures settle; the editor never touches
// voices or buffers belonging to the live processor.
using Values = std::array<double, 22>;
using Spectrum = std::array<double, 48>;

class BreedView final : public CView {
public:
    explicit BreedView(EditController& ctl) : CView({26,600,207,646}), source(dynamic_cast<GenesisProgramSource*>(&ctl)) { setWantsIdle(true); }
    void onIdle() override {
        std::string next = source ? source->breedingLabel() : "";
        if (next != label) { label = next; invalid(); }
    }
    void draw(CDrawContext* ctx) override {
        auto b = getViewSize();
        fill(ctx,b,screen);
        text(ctx,{b.left,b.top,b.right-48,b.bottom},label.c_str(),13.,acid,kCenterText,kBoldFace);
        text(ctx,{b.right-47,b.top,b.right,b.bottom},"Undo",12.,muted,kCenterText);
        setDirty(false);
    }
    void onMouseDownEvent(MouseDownEvent& e) override {
        if (source && e.buttonState.isLeft()) {
            source->breedingAction(e.mousePosition.x > getViewSize().right-48);
            e.consumed = true;
            e.ignoreFollowUpMoveAndUpEvents(true);
        }
    }
private:
    GenesisProgramSource* source;
    std::string label;
};

class InstrumentPanel final : public CView {
public:
    explicit InstrumentPanel(EditController& ctl)
        : CView({0, 0, width, height}), ctl(ctl) {
        setMouseEnabled(false);
        setWantsIdle(true);
        reloadProbe();
        pending = read();
        refresh();
    }
    ~InstrumentPanel() noexcept override { genesis_destroy(probe); }

    void onIdle() override {
        const auto payload = genesisProgramData(&ctl);
        const bool changed = payload.revision != revision;
        if (changed) reloadProbe();
        const auto values = read();
        if (changed || values != pending) {
            pending = values;
            ready = false;
            refreshAt = Clock::now() + std::chrono::milliseconds(100);
            invalid();
        }
        if (!ready && probe && Clock::now() >= refreshAt) {
            refresh();
            invalid();
        }
    }
    void draw(CDrawContext* ctx) override {
        const auto p = program(ctl);
        const auto& species = p == 1 && custom ? customSpecies : programs[p];
        const bool graft = pending[3] >= .5;
        ctx->setDrawMode(kAntiAliasing | kNonIntegralMode);
        fill(ctx, {0,0,width,height}, chassis);
        fill(ctx, {0,0,width,65}, screen);
        line(ctx, {0,65}, {width,65}, rule);
        for (int bar = 0; bar < 4; ++bar) {
            const double x = 23 + bar * 6., span = (bar == 0 || bar == 3) ? 7. : 12.;
            line(ctx,{x,33+span},{x+6,33-span},acid,3.);
        }
        text(ctx,{68,6,191,26},"R E N A T",10.,muted,kLeftText,kBoldFace);
        text(ctx,{66,22,262,58},"GENESIS",28.,ink,kLeftText,kBoldFace);
        text(ctx,{426,14,538,52},"VARIATION",11.,muted,kRightText,kBoldFace);
        line(ctx,{768,11},{768,54},rule);

        // Factory browser and interaction hints live outside the patch surface.
        fill(ctx,{15,78,218,655},panel);
        text(ctx,{29,82,205,111},"SPECIES LIBRARY",12.,muted,kLeftText,kBoldFace);
        line(ctx,{29,530},{204,530},rule);
        line(ctx,{29,595},{204,595},rule);
        text(ctx,{29,602,205,623},"Shift + drag for fine edits",12.,muted);
        text(ctx,{29,627,205,648},"Double-click to reset",12.,muted);

        fill(ctx,{231,78,1025,207},screen);
        fill(ctx,{231,78,235,207},graft ? lilac : acid);
        text(ctx,{249,87,640,107},species.family,13.,graft ? lilac : acid);
        text(ctx,{247,108,650,150},species.name,34.,ink,kLeftText,kBoldFace);
        text(ctx,{250,151,615,166},"HOLD A VOICE TO ISOLATE",10.,muted,kLeftText,kBoldFace);
        drawSpectrum(ctx, {633,90,1010,193}, graft);

        if (p == 0) {
            heading(ctx,{231,220,1025,333},"DUET PERFORMANCE",acid);
            heading(ctx,{231,347,621,552},"PHASE ORGANISM",acid);
            heading(ctx,{634,347,1025,552},"RING ORGANISM",lilac);
            text(ctx,{247,380,610,420},"Phase modulation",23.,ink,kLeftText,kBoldFace);
            text(ctx,{650,380,1010,420},graft ? "PM graft" : "Ring modulation",23.,ink,kLeftText,kBoldFace);
            text(ctx,{248,430,608,462},"2:1 sine modulator     ·     1.5 rad",15.,muted);
            text(ctx,{650,430,1010,462},graft ? "Triangle × PM donor" : "Triangle × 3:1 sine",15.,muted);
            text(ctx,{248,481,609,514},"Velocity-sensitive amplitude",15.,muted);
            text(ctx,{650,481,1011,514},"2.1 kHz low-pass filter",15.,muted);
            heading(ctx,{231,567,1025,655},"INTERACTION",lilac);
            text(ctx,{247,600,1006,635},"Reciprocal modulation  /  one-sample feedback delay",16.,ink);
        } else {
            heading(ctx,{231,220,1025,309},"OSCILLATOR",acid);
            heading(ctx,{231,322,693,425},"AMPLITUDE ENVELOPE",warm);
            heading(ctx,{705,322,1025,425},"FILTER",lilac);
            heading(ctx,{231,438,577,531},"MOTION",lilac);
            heading(ctx,{590,438,1025,531},"EFFECTS",warm);
            heading(ctx,{231,545,1025,655},"MODULATION MATRIX",acid);
        }
        setDirty(false);
    }
private:
    void reloadProbe() {
        const auto payload = genesisProgramData(&ctl);
        genesis_destroy(probe);
        custom = payload.size != 0;
        probe = custom ? genesis_create_patch(48000.,payload.data,payload.size) : genesis_create(48000.);
        revision = payload.revision;
        levels.fill(0.);
    }
    Values read() const {
        Values v {};
        for (unsigned i = 0; i < v.size(); ++i) v[i] = ctl.getParamNormalized(i);
        return v;
    }
    void refresh() {
        if (!probe) return;
        genesis_reset(probe);
        for (unsigned i = 0; i < pending.size(); ++i) genesis_param(probe,i,pending[i]);
        genesis_note(probe,69,112);
        std::array<float,1024> left {}, right {};
        for (int i = 0; i < 4; ++i)
            genesis_render(probe,left.data(),right.data(),static_cast<int>(left.size()));
        for (size_t i = 0; i < left.size(); ++i)
            left[i] *= static_cast<float>(.5 - .5 * std::cos(tau * i / (left.size()-1)));
        for (size_t band = 0; band < levels.size(); ++band) {
            const double hz = 60. * std::pow(250., double(band) / (levels.size()-1));
            const double coeff = 2. * std::cos(tau * hz / 48000.);
            double a = 0, b = 0;
            for (float s : left) {
                const auto next = s + coeff * a - b;
                b = a; a = next;
            }
            const double mag = std::sqrt(std::max(0.,a*a+b*b-coeff*a*b)) / 256.;
            levels[band] = std::clamp(1. + 20. * std::log10(std::max(1e-6,mag)) / 84.,0.,1.);
        }
        ready = true;
    }
    void drawSpectrum(CDrawContext* ctx, CRect b, bool graft) const {
        text(ctx,{b.left,b.top,b.right,b.top+17},
             !probe ? "Reference unavailable" : ready ? "A4 REFERENCE SPECTRUM" : "UPDATING A4 REFERENCE",
             10.,muted,kRightText,kBoldFace);
        const double bottom=b.bottom-17, h=bottom-b.top-23, step=b.getWidth()/levels.size();
        for (int n = 0; n <= 3; ++n)
            line(ctx,{b.left,bottom-h*n/3},{b.right,bottom-h*n/3},rule);
        for (size_t i=0; i<levels.size(); ++i) {
            const auto x = b.left + i*step, y=bottom-h*levels[i];
            if (y < bottom) {
                fill(ctx,{x,y,x+step-2,bottom},graft ? CColor{108,94,144} : CColor{98,118,64});
                fill(ctx,{x,y,x+step-2,y+1.4},graft ? lilac : acid);
            }
        }
        text(ctx,{b.left,bottom+2,b.left+100,b.bottom+3},"60 Hz",10.,muted);
        text(ctx,{b.right-100,bottom+2,b.right,b.bottom+3},"15 kHz",10.,muted,kRightText);
    }
    EditController& ctl;
    void* probe {};
    bool custom {};
    uint64_t revision {};
    Values pending {};
    Spectrum levels {};
    bool ready {};
    Clock::time_point refreshAt {};
};
#include "voice_lab.inc"

class GenesisEditor final : public Steinberg::Vst::VSTGUIEditor,
                            public Steinberg::IPlugViewContentScaleSupport {
public:
    explicit GenesisEditor(EditController* controller)
        : VSTGUIEditor(controller) {
        Steinberg::ViewRect size(0, 0, width, height);
        setRect(size);
    }
    DEF_INTERFACES_1(Steinberg::IPlugViewContentScaleSupport, VSTGUIEditor)
    REFCOUNT_METHODS(VSTGUIEditor)

    Steinberg::tresult PLUGIN_API canResize() override { return Steinberg::kResultTrue; }

    Steinberg::tresult PLUGIN_API checkSizeConstraint(Steinberg::ViewRect* r) override {
        if (!r) return Steinberg::kInvalidArgument;
        const auto factor = std::clamp(r->getWidth() / double(width), .70 * dpi, 2.5 * dpi);
        r->right = r->left + static_cast<int>(std::lround(width * factor));
        r->bottom = r->top + static_cast<int>(std::lround(height * factor));
        return Steinberg::kResultTrue;
    }

    Steinberg::tresult PLUGIN_API onSize(Steinberg::ViewRect* size) override {
        if (!size || size->getWidth() <= 0 || size->getHeight() <= 0) return Steinberg::kInvalidArgument;
        scale = size->getWidth() / double(width);
        if (frame && !frame->setZoom(scale)) return Steinberg::kResultFalse;
        return VSTGUIEditor::onSize(size);
    }

    Steinberg::tresult PLUGIN_API setContentScaleFactor(ScaleFactor factor) override {
        if (!std::isfinite(factor) || factor < .25f || factor > 8.f)
            return Steinberg::kInvalidArgument;
        const auto next = scale * factor / dpi;
        dpi = factor;
        Steinberg::ViewRect size(0, 0, static_cast<int>(std::lround(width * next)),
                                 static_cast<int>(std::lround(height * next)));
        if (frame && plugFrame) return plugFrame->resizeView(this, &size);
        return onSize(&size);
    }

    CMessageResult notify(CBaseObject* sender, const char* message) override {
        if (frame && getController()) {
            const bool legacy = program(*getController()) == 0;
            bool perform = !lab || !lab->isVisible();
            for (auto view : auditionViews) view->setVisible(perform);
            for (auto view : legacyViews) view->setVisible(legacy && perform);
            for (auto view : synthViews) view->setVisible(!legacy && perform);
        }
        return VSTGUIEditor::notify(sender,message);
    }

#if SMTG_OS_LINUX
    Steinberg::tresult PLUGIN_API isPlatformTypeSupported(Steinberg::FIDString type) override {
        return type && std::strcmp(type, Steinberg::kPlatformTypeX11EmbedWindowID) == 0
            ? Steinberg::kResultTrue : Steinberg::kResultFalse;
    }
#endif

    bool PLUGIN_API open(void* parent, const PlatformType& type) override {
        if (frame || !parent) return false;
        IPlatformFrameConfig* config = nullptr;
#if SMTG_OS_LINUX
        auto* factory = getPlatformFactory().asLinuxFactory();
        if (!factory) return false;
        if (!factory->getRunLoop() && !Steinberg::Linux::setupVSTGUIRunloop(plugFrame))
            return false;
        // X11 initializes its XCB connection when opening with a host run loop.
        X11::FrameConfig x11;
        x11.runLoop = factory->getRunLoop();
        config = &x11;
#endif
        frame = new CFrame({0, 0, width, height}, this);
        frame->setBackgroundColor(chassis);
        if (!frame->open(parent, type, config)) {
            frame->forget();
            frame = nullptr;
            return false;
        }
        auto& ctl = *getController();
        frame->addView(new InstrumentPanel(ctl));
        frame->addView(new BreedView(ctl));
        frame->addView(new Choice({24,116,209,508},4,7,ctl));
        frame->addView(new Choice({551,15,745,51},3,2,ctl));
        auditionViews={new VoiceAudition({249,170,420,196},true,ctl),new VoiceAudition({429,170,610,196},false,ctl)};
        for(auto view:auditionViews) frame->addView(view);
        frame->addView(new ParameterDial({784,8,1014,55},{2,"Output",ink,true},ctl));
        frame->addView(new ParameterDial({30,541,201,588},{20,"Pitch bend",muted,true},ctl));

        auto add = [&](CRect box, unsigned id, CColor color, bool slider = false,
                       bool legacy = false) {
            auto* view = new ParameterDial(box,{id,names[id],color,slider},ctl);
            frame->addView(view);
            (legacy ? legacyViews : synthViews).push_back(view);
            view->setVisible((program(ctl)==0) == legacy);
        };
        add({249,259,426,316},0,acid,true,true);
        add({450,259,627,316},1,lilac,true,true);
        add({665,251,822,319},19,acid,false,true);
        add({850,251,1006,319},21,acid,false,true);

        const unsigned oscillator[] {5,0,1,19,21};
        for (unsigned n=0;n<5;++n) {
            const double x=244.+155.*n;
            add({x,248,x+152,301},oscillator[n],acid);
        }
        for (unsigned n=0;n<4;++n) {
            const double x=242.+112.*n;
            add({x,358,x+108,414},6+n,warm);
        }
        add({718,355,858,414},10,lilac);
        add({866,355,1013,414},11,lilac);
        add({244,470,388,523},12,lilac);
        add({408,470,560,523},13,lilac);
        add({606,469,787,521},14,warm,true);
        add({815,469,1008,521},15,warm,true);
        for (unsigned n=0;n<2;++n) {
            const double x=247.+201.*n;
            auto* v=new Choice({x,579,x+182.,637},16+n,4,ctl);
            frame->addView(v);
            synthViews.push_back(v);
            v->setVisible(program(ctl)!=0);
        }
        add({659,586,1006,639},18,acid,true);
        lab=new VoiceLab(ctl);
        frame->addView(lab);
        frame->addView(new LabSwitch(*lab));
        if (scale != 1.f) frame->setZoom(scale);
        setIdleRate(33);
        return true;
    }
    void PLUGIN_API close() override {
        lab=nullptr; auditionViews.clear();
        legacyViews.clear();
        synthViews.clear();
        if (frame) {
            frame->close();
            frame = nullptr;
        }
    }
private:
    double scale {1.};
    double dpi {1.};
    VoiceLab* lab {};
    std::vector<CView*> synthViews, legacyViews, auditionViews;
};

} // namespace

Steinberg::IPlugView* createGenesisView(Steinberg::Vst::EditController* controller) {
    return new GenesisEditor(controller);
}
