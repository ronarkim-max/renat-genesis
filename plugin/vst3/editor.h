#pragma once

namespace Steinberg {
class IPlugView;
namespace Vst {
class EditController;
}
}

// The caller receives the initial IPlugView reference.
Steinberg::IPlugView* createGenesisView(Steinberg::Vst::EditController* controller);
