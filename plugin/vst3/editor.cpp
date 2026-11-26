#include "editor.h"
#include "engine.h"
#include "public.sdk/source/vst/vstguieditor.h"
#include "pluginterfaces/gui/iplugviewcontentscalesupport.h"
#include "vstgui/lib/cgraphicspath.h"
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

namespace {
using namespace VSTGUI;
using Steinberg::Vst::EditController;
using Steinberg::kResultOk;
using Clock = std::chrono::steady_clock;

constexpr int width = 828;
constexpr int height = 496;
constexpr double tau = 6.283185307179586;
constexpr CColor chassis {28, 30, 30};
constexpr CColor screen {17, 21, 22};
constexpr CColor edge {61, 67, 66};
constexpr CColor rule {49, 55, 55};
constexpr CColor ink {239, 240, 229};
constexpr CColor muted {163, 171, 163};
constexpr CColor acid {206, 240, 111};
constexpr CColor lilac {185, 166, 246};
constexpr std::array<double, 3> defaults {.40, .32, .75};
constexpr std::array<const char*, 3> names {"Blend", "Coupling", "Output"};
constexpr std::array<CColor, 3> colors {acid, lilac, ink};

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

class ParameterDial final : public CView {
public:
    ParameterDial(CRect bounds, unsigned index, EditController& controller)
        : CView(bounds), index(index), controller(controller),
          value(controller.getParamNormalized(index)) {
        setWantsFocus(true);
        setWantsIdle(true);
    }
    ~ParameterDial() noexcept override { finishGesture(); }

    void onIdle() override {
        const double current = controller.getParamNormalized(index);
        if (current != value) {
            value = current;
            invalid();
        }
    }

    void draw(CDrawContext* ctx) override {
        ctx->setDrawMode(kAntiAliasing | kNonIntegralMode);
        auto box = getViewSize();
        const double x = box.left + 44., y = box.top + 46.;
        fill(ctx, box, chassis);
        // A full turn has a deliberate lower notch, keeping min and max distinct.
        const auto position = [x, y](double normalized, double radius) {
            const double angle = tau * (.375 + normalized * .75);
            return CPoint{x + std::cos(angle) * radius, y + std::sin(angle) * radius};
        };
        for (int tick = 0; tick <= 36; ++tick) {
            const double amount = tick / 36.;
            line(ctx, position(amount, 27.), position(amount, tick % 6 == 0 ? 33. : 30.),
                 amount <= value ? colors[index] : edge, 1.55);
        }
        disc(ctx, x, y + 2., 23.5, {12, 15, 15});
        disc(ctx, x, y, 23.5, {85, 90, 84});
        disc(ctx, x, y, 22.3, {47, 51, 50});
        disc(ctx, x, y, 19.4, {54, 58, 56});
        line(ctx, position(value, 10.), position(value, 21.), colors[index], 2.75);

        const double start = box.left + 91.;
        text(ctx, {start, box.top + 6, box.right - 4, box.top + 33},
             names[index], 19, ink, kLeftText, kBoldFace);
        char display[48];
        if (index == 0) {
            const int b = static_cast<int>(std::lround(100. * value));
            std::snprintf(display, sizeof(display), "%d A   /   %d B", 100 - b, b);
        } else if (index == 1) {
            std::snprintf(display, sizeof(display), "%.1f %%", 100. * value);
        } else if (value <= 0.) {
            std::snprintf(display, sizeof(display), "Mute");
        } else {
            const double db = 20. * std::log10(value / .75);
            std::snprintf(display, sizeof(display), "%+.1f dB", db);
        }
        text(ctx, {start, box.top + 36, box.right - 8, box.top + 57},
             display, 15., colors[index]);
        const auto baseline = box.top + 70.;
        fill(ctx, {start, baseline, box.right - 24, baseline + 2}, edge);
        if (value > 0.) {
            fill(ctx, {start, baseline, start + (box.right - 24 - start) * value, baseline + 2},
                 colors[index]);
        }
        setDirty(false);
    }

    void onMouseDownEvent(MouseDownEvent& event) override {
        if (!event.buttonState.isLeft()) return;
        getFrame()->setFocusView(this);
        startGesture();
        if (event.clickCount >= 2) {
            setValue(defaults[index]);
            finishGesture();
            event.ignoreFollowUpMoveAndUpEvents(true);
        } else {
            lastY = event.mousePosition.y;
        }
        event.consumed = true;
    }
    void onMouseMoveEvent(MouseMoveEvent& event) override {
        if (!editing) return;
        const double sensitivity = event.modifiers.has(ModifierKey::Shift) ? 1400. : 160.;
        setValue(value + (lastY - event.mousePosition.y) / sensitivity);
        lastY = event.mousePosition.y;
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
            value = controller.getParamNormalized(index);
            controller.beginEdit(index);
            editing = true;
        }
    }
    void setValue(double next) {
        next = std::clamp(next, 0., 1.);
        if (value == next) return;
        controller.setParamNormalized(index, next);
        controller.performEdit(index, next);
        value = next;
        invalid();
    }
    void finishGesture() {
        if (editing) { controller.endEdit(index); editing = false; }
    }
    void nudge(double step) {
        startGesture();
        setValue(value + step);
        finishGesture();
    }

    unsigned index;
    EditController& controller;
    double value;
    double lastY {};
    bool editing {};
};

class TopologySwitch final : public CView {
public:
    explicit TopologySwitch(EditController& controller)
        : CView({557, 18, 801, 60}), controller(controller) {
        setWantsFocus(true);
        setWantsIdle(true);
        child = controller.getParamNormalized(3) >= .5;
    }
    void onIdle() override {
        const bool next = controller.getParamNormalized(3) >= .5;
        if (next != child) { child = next; invalid(); }
    }
    void draw(CDrawContext* ctx) override {
        const auto box = getViewSize();
        fill(ctx, box, edge);
        fill(ctx, {box.left+1, box.top+1, box.right-1, box.bottom-1}, screen);
        const auto middle = (box.left + box.right) * .5;
        const CRect left {box.left + 3, box.top + 3, middle, box.bottom - 3};
        const CRect right {middle, box.top + 3, box.right - 3, box.bottom - 3};
        fill(ctx, child ? right : left, child ? lilac : acid);
        text(ctx, left, "Parent", 15, child ? muted : screen, kCenterText, kBoldFace);
        text(ctx, right, "Offspring", 15, child ? screen : muted, kCenterText, kBoldFace);
        setDirty(false);
    }
    void onMouseDownEvent(MouseDownEvent& event) override {
        if (!event.buttonState.isLeft()) return;
        getFrame()->setFocusView(this);
        select(event.mousePosition.x >= getViewSize().getCenter().x);
        event.consumed = true;
        event.ignoreFollowUpMoveAndUpEvents(true);
    }
    void onKeyboardEvent(KeyboardEvent& event) override {
        if (event.type != EventType::KeyDown) return;
        if (event.virt == VirtualKey::Left || event.virt == VirtualKey::Home)
            select(false);
        else if (event.virt == VirtualKey::Right || event.virt == VirtualKey::End)
            select(true);
        else if (event.character == U' ' && !event.isRepeat)
            select(!child);
        else return;
        event.consumed = true;
    }
private:
    void select(bool next) {
        if (next == (controller.getParamNormalized(3) >= .5)) return;
        controller.beginEdit(3);
        controller.setParamNormalized(3, next ? 1. : 0.);
        controller.performEdit(3, next ? 1. : 0.);
        controller.endEdit(3);
        child = next;
        invalid();
    }
    EditController& controller;
    bool child {};
};

// Ten cycles of the reference note. These are offline previews on the UI thread.
// A/B are rendered in isolation at the mix output, with both feedback paths intact.
constexpr int previewSamples = 1152;
using Wave = std::array<float, previewSamples>;

bool renderReference(Wave& wave, int species, double coupling, bool child) {
    void* engine = genesis_create(48000.);
    if (!engine) return false;
    genesis_param(engine, 0, species);
    genesis_param(engine, 1, coupling);
    genesis_param(engine, 2, .75);
    genesis_param(engine, 3, child ? 1. : 0.);
    genesis_note(engine, 69, 112);
    std::array<float, 512> left {}, right {};
    for (int block = 0; block < 8; ++block)
        genesis_render(engine, left.data(), right.data(), static_cast<int>(left.size()));
    Wave rightOutput {};
    genesis_render(engine, wave.data(), rightOutput.data(), previewSamples);
    genesis_destroy(engine);
    return true;
}

void portrait(CDrawContext* ctx, const Wave& wave, double cx, CColor color) {
    // Wrap successive reference cycles around an oblique cylinder. Radius
    // encodes instantaneous amplitude; the depth axis encodes cycle number.
    constexpr double samplesPerCycle = 48000. / 440.;
    float peak = 0.f;
    for (float sample : wave) peak = std::max(peak, std::abs(sample));
    if (peak < 1e-8f) return;
    for (int layer = 0; layer < 28; ++layer) {
        auto path = owned(ctx->createGraphicsPath());
        if (!path) return;
        const double depth = layer / 27.;
        for (int step = 0; step <= 200; ++step) {
            const double phase = step / 200.;
            const double frame = (9. * depth + phase) * samplesPerCycle;
            const int i = static_cast<int>(frame);
            const double sample = wave[i] + (wave[i + 1] - wave[i]) * (frame - i);
            const double theta = phase * tau;
            const double r = 1. + .40 * sample / peak;
            const double u = 75. * r * std::cos(theta);
            const double v = 43. * r * std::sin(theta);
            const double x = cx + u + .44 * v + 46. * (depth - .5);
            const double y = 193. + v - .23 * u - 41. * (depth - .5);
            if (step == 0) path->beginSubpath(x, y);
            else path->addLine(x, y);
        }
        CColor stroke = color;
        stroke.alpha = static_cast<uint8_t>(44. + 163. * depth);
        ctx->setFrameColor(stroke);
        ctx->setLineWidth(layer == 27 ? 1.6 : .85);
        ctx->drawGraphicsPath(path, CDrawContext::kPathStroked);
    }
}

class InstrumentPanel final : public CView {
public:
    explicit InstrumentPanel(EditController& controller)
        : CView({0, 0, width, height}), controller(controller) {
        setMouseEnabled(false);
        setWantsIdle(true);
        updateReferences(controller.getParamNormalized(1), controller.getParamNormalized(3) >= .5);
    }

    void onIdle() override {
        const double next = controller.getParamNormalized(1);
        const bool child = controller.getParamNormalized(3) >= .5;
        if (child != renderedChild || (next != renderedCoupling && Clock::now() >= nextPreview)) {
            updateReferences(next, child);
            invalid();
        }
    }

    void draw(CDrawContext* ctx) override {
        ctx->setDrawMode(kAntiAliasing | kNonIntegralMode);
        fill(ctx, {0, 0, width, height}, chassis);
        // Silkscreen mark on the instrument fascia.
        for (int bar = 0; bar < 4; ++bar) {
            const double x = 29. + 6. * bar;
            const double span = (bar == 0 || bar == 3) ? 7. : 13.;
            line(ctx, {x, 33. + span}, {x + 6., 33. - span}, acid, 3.);
        }
        text(ctx, {74, 10, 129, 31}, "RENAT", 12, muted, kLeftText, kBoldFace);
        text(ctx, {72, 25, 308, 64}, "GENESIS", 31, ink, kLeftText, kBoldFace);
        text(ctx, {353, 23, 541, 51}, "GENOME", 12, muted, kRightText, kBoldFace);
        fill(ctx, {20, 77, 808, 327}, edge);
        fill(ctx, {21, 78, 807, 326}, screen);
        for (int y = 95; y < 282; y += 12) {
            for (int x = 34; x < 802; x += 12)
                ctx->drawPoint({double(x), double(y)}, {47, 54, 52});
        }

        text(ctx, {39, 87, 260, 109}, "A   /   PHASE MODULATION", 12, acid, kLeftText, kBoldFace);
        text(ctx, {555, 87, 789, 109}, renderedChild ? "B   /   PM–RING OFFSPRING" : "B   /   RING MODULATION", 12, lilac, kRightText, kBoldFace);
        if (referenceReady) {
            portrait(ctx, waves[0], 222., acid);
            portrait(ctx, waves[1], 606., lilac);
        }
        const CColor wire = renderedCoupling > 0. ? muted : edge;
        line(ctx, {355, 184}, {473, 184}, wire);
        line(ctx, {468, 180}, {473, 184}, wire);
        line(ctx, {468, 188}, {473, 184}, wire);
        line(ctx, {355, 199}, {473, 199}, wire);
        line(ctx, {355, 199}, {360, 195}, wire);
        line(ctx, {355, 199}, {360, 203}, wire);
        text(ctx, {344, 210, 484, 231}, "1-sample delay", 11., muted, kCenterText);

        fill(ctx, {22, 280, 806, 325}, {24, 29, 29});
        line(ctx, {22., 280.}, {806., 280.}, rule);
        text(ctx, {39, 289, 261, 315}, "2:1 sine  /  PM carrier", 13, ink);
        text(ctx, {296, 289, 532, 315}, referenceReady ? "A4 reference portraits" : "Preview unavailable",
             12, muted, kCenterText);
        text(ctx, {540, 289, 789, 315}, renderedChild ? "Tri × PM graft  /  LP 2.1 kHz" : "Tri × 3:1 sine  /  LP 2.1 kHz", 13, ink, kRightText);
        line(ctx, {20, 344}, {808, 344}, rule);
        line(ctx, {282, 355}, {282, 443}, rule);
        line(ctx, {546, 355}, {546, 443}, rule);
        line(ctx, {20, 454}, {808, 454}, rule);
        text(ctx, {28, 463, 803, 486}, "Drag vertically to adjust    ·    Shift for fine control    ·    Double-click to reset",
             12, muted);
        setDirty(false);
    }
private:
    void updateReferences(double next, bool child) {
        referenceReady = renderReference(waves[0], 0, next, child) && renderReference(waves[1], 1, next, child);
        renderedChild = child;
        renderedCoupling = next;
        nextPreview = Clock::now() + std::chrono::milliseconds(120);
    }
    EditController& controller;
    std::array<Wave, 2> waves {};
    double renderedCoupling {};
    bool referenceReady {};
    bool renderedChild {};
    Clock::time_point nextPreview {};
};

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

    Steinberg::tresult PLUGIN_API setContentScaleFactor(ScaleFactor factor) override {
        if (!std::isfinite(factor) || factor < .25f || factor > 8.f)
            return Steinberg::kInvalidArgument;
        if (scale == factor) return Steinberg::kResultTrue;
        if (frame && !frame->setZoom(factor)) return Steinberg::kResultFalse;
        scale = factor;
        Steinberg::ViewRect size(0, 0, static_cast<int>(std::lround(width * scale)),
                                 static_cast<int>(std::lround(height * scale)));
        setRect(size);
        if (frame && plugFrame) plugFrame->resizeView(this, &size);
        return Steinberg::kResultTrue;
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
        frame->addView(new InstrumentPanel(*getController()));
        frame->addView(new TopologySwitch(*getController()));
        for (unsigned index = 0; index < 3; ++index) {
            const double x = 20. + 264. * index;
            frame->addView(new ParameterDial({x, 353, x + 258, 443}, index, *getController()));
        }
        if (scale != 1.f) frame->setZoom(scale);
        setIdleRate(33);
        return true;
    }
    void PLUGIN_API close() override {
        if (frame) {
            frame->close();
            frame = nullptr;
        }
    }
private:
    float scale {1.f};
};

} // namespace

Steinberg::IPlugView* createGenesisView(Steinberg::Vst::EditController* controller) {
    return new GenesisEditor(controller);
}
