// Included inside the editor translation unit to share its drawing primitives.
class VoiceLab final : public CView {
public:
    explicit VoiceLab(EditController& controller)
        : CView({231,78,1025,655}), ctl(controller),
          source(dynamic_cast<GenesisProgramSource*>(&ctl)),
          gallery(dynamic_cast<GenesisGallery*>(&ctl)) {
        setWantsFocus(true);
        setWantsIdle(true);
        setVisible(false);
    }
    ~VoiceLab() noexcept override { genesis_inspector_close(session); }

    void openLab(bool open) {
        setVisible(open);
        if (open) {
            syncSource();
            getFrame()->setFocusView(this);
            invalid();
        }
    }
    void onIdle() override {
        if (!isVisible()) return;
        syncSource();
        const std::string next = gallery ? gallery->candidateInfo() : "";
        const bool valid = ctl.getParamNormalized(102) > .5;
        unsigned generation = static_cast<unsigned>(std::lround(ctl.getParamNormalized(97)*64.));
        unsigned population = static_cast<unsigned>(std::lround(ctl.getParamNormalized(96)*4.));
        std::array<int,4> energy {};
        for (int i=0;i<4;++i) energy[i] = static_cast<int>(std::lround(ctl.getParamNormalized(98+i)*100));
        if (next != candidate || valid != live || gen != generation || pop != population || energy != energies) {
            candidate = next; live=valid; gen=generation; pop=population; energies=energy;
            invalid();
        }
    }
    void draw(CDrawContext* ctx) override {
        ctx->setDrawMode(kAntiAliasing | kNonIntegralMode);
        fill(ctx,getViewSize(),panel);
        text(ctx,{249,86,462,124},"Voice lab",26.,ink,kLeftText,kBoldFace);
        if (!session) {
            text(ctx,{250,150,1005,182},"Choose a population from the species library.",17.,ink);
            text(ctx,{250,190,1005,219},"Duet retains its original fixed pair and performance controls.",13.,muted);
            setDirty(false); return;
        }
        char voice[180];
        std::snprintf(voice,sizeof(voice),"%zu / %zu    %s",organism+1,total,organismName);
        fill(ctx,{482,87,1010,125},screen);
        text(ctx,{484,88,527,124},"‹",20.,lilac,kCenterText);
        text(ctx,{532,88,961,124},voice,15.,ink,kCenterText);
        text(ctx,{965,88,1007,124},"›",20.,lilac,kCenterText);
        const char* labels[]={"Engine & mix","Interaction","Modulation matrix"};
        for (unsigned i=0;i<3;++i) {
            const double x=249.+i*250.;
            fill(ctx,{x,142,x+245.,179},section==i ? acid : screen);
            text(ctx,{x,142,x+245.,179},labels[i],14.,section==i?screen:muted,kCenterText,kBoldFace);
        }
        for (size_t i=0;i<rowsPerPage;++i) {
            const auto idx = start+i;
            GenesisInspectorRow row {};
            if (!genesis_inspector_info(session,idx,&row)) break;
            const double y=190.+i*40.;
            const bool active=idx==selected;
            fill(ctx,{248,y,1010,y+38},active?CColor{43,49,47}:screen);
            if (active) fill(ctx,{248,y,251,y+38},lilac);
            text(ctx,{263,y,665,y+38},row.label,14.,ink);
            text(ctx,{666,y,923,y+38},row.display,14.,acid,kRightText);
            if (!row.action) {
                text(ctx,{924,y,966,y+38},"−",18.,muted,kCenterText);
                text(ctx,{966,y,1008,y+38},"+",18.,ink,kCenterText);
            }
        }
        fill(ctx,{248,444,368,478},screen);
        text(ctx,{249,444,273,478},"‹",17.,muted,kCenterText);
        char page[40];
        std::snprintf(page,sizeof(page),"%zu / %zu", start/rowsPerPage+1,
                      std::max<size_t>(1,(fields+rowsPerPage-1)/rowsPerPage));
        text(ctx,{273,444,342,478},page,12.,ink,kCenterText);
        text(ctx,{342,444,366,478},"›",17.,muted,kCenterText);
        text(ctx,{387,444,792,478},status.c_str(),12.,muted);
        fill(ctx,{828,444,1009,478},dirty?acid:screen);
        text(ctx,{828,444,1009,478},"Apply to custom slot",13.,dirty?screen:muted,kCenterText,kBoldFace);

        line(ctx,{248,493},{1009,493},rule);
        text(ctx,{250,503,429,539},"Discovery gallery",15.,ink,kLeftText,kBoldFace);
        text(ctx,{453,503,917,539},candidate.c_str(),14.,lilac);
        if (gallery && !candidate.empty() && candidate[0]>='0' && candidate[0]<='9') {
            text(ctx,{922,503,966,539},"‹",19.,ink,kCenterText);
            text(ctx,{966,503,1010,539},"›",19.,ink,kCenterText);
        }
        line(ctx,{248,550},{1009,550},rule);
        text(ctx,{250,561,420,592},"Live ecology",15.,ink,kLeftText,kBoldFace);
        if (!live) text(ctx,{453,561,1008,592},"Waiting for host telemetry",13.,muted);
        else {
            char summary[90]; std::snprintf(summary,sizeof(summary),"%u organisms   /   Generation %u",pop,gen);
            text(ctx,{453,561,1009,592},summary,14.,acid);
            for (unsigned i=0;i<std::min<unsigned>(pop,4);++i) {
                const double x=251+i*189.;
                char e[64]; std::snprintf(e,sizeof(e),"Organism %u   ·   %d%%",i+1,energies[i]);
                text(ctx,{x,602,x+167,626},e,12.,muted);
                fill(ctx,{x,632,x+165,635},edge);
                fill(ctx,{x,632,x+165*energies[i]/100.,635},acid);
            }
        }
        setDirty(false);
    }

    void onMouseDownEvent(MouseDownEvent& e) override {
        if (!e.buttonState.isLeft()) return;
        getFrame()->setFocusView(this);
        e.consumed=true; // Modal surface for mouse events, including its empty regions.
        const auto x=e.mousePosition.x, y=e.mousePosition.y;
        if (!session) return;
        if (y >= 87 && y <= 125 && x >= 482) {
            setOrganism(x < 746 ? -1 : 1);
        } else if (y >= 142 && y <= 179 && x>=249 && x<999) {
            section=static_cast<unsigned>((x-249)/250.); selectSection();
        } else if (y>=190 && y<430 && x>=248) {
            selected=start+static_cast<size_t>((y-190)/40.);
            GenesisInspectorRow row {};
            if (genesis_inspector_info(session,selected,&row)) {
                if (row.action || x>=924) change(x<966?-1.:1.);
                else { dragX=x; dragInitial=row.value; dragging=true; }
            }
        } else if (y>=444 && y<=478) {
            if (x<368) turnPage(x<309?-1:1);
            else if (x>=828) apply();
        } else if (gallery && y>=503 && y<=539 && x>=922) {
            gallery->stepCandidate(x<966?-1:1);
        }
        invalid();
    }
    void onMouseMoveEvent(MouseMoveEvent& e) override {
        if (!dragging) return;
        GenesisInspectorRow row {};
        if (genesis_inspector_info(session,selected,&row) && !row.action) {
            const double scale=e.modifiers.has(ModifierKey::Shift)?1800.:240.;
            const double steps=std::round((e.mousePosition.x-dragX)*(row.max-row.min)/(scale*row.step));
            writeField(dragInitial+steps*row.step);
        }
        e.consumed=true;
    }
    void onMouseUpEvent(MouseUpEvent& e) override { dragging=false; e.consumed=true; }
    void onMouseCancelEvent(MouseCancelEvent& e) override { dragging=false; e.consumed=true; }
    void onKeyboardEvent(KeyboardEvent& e) override {
        if (e.type!=EventType::KeyDown || !session) return;
        if(e.virt==VirtualKey::Left || e.virt==VirtualKey::Right)
            change(e.virt==VirtualKey::Left?-1.:1.);
        else if (e.virt==VirtualKey::Up && selected>0) --selected;
        else if (e.virt==VirtualKey::Down && selected+1<fields) ++selected;
        else if (e.virt==VirtualKey::PageUp || e.virt==VirtualKey::PageDown) turnPage(e.virt==VirtualKey::PageUp?-1:1);
        else if (e.virt==VirtualKey::Return) apply();
        else return;
        start = selected/rowsPerPage*rowsPerPage;
        e.consumed=true; invalid();
    }
private:
    static constexpr size_t rowsPerPage=6;
    void syncSource() {
        auto data=genesisProgramData(&ctl);
        const auto p=program(ctl);
        if (p==sourceProgram && data.revision==revision) return;
        const bool discarded=dirty;
        genesis_inspector_close(session);
        session=genesis_inspector_open(p,data.data,data.size);
        sourceProgram=p; revision=data.revision;
        dragging=dirty=false;
        organism=section=0;
        selectSection();
        status=discarded ? "Program changed · staged edits discarded" : "Drag a field or use − / +";
        invalid();
    }
    void selectSection() {
        total=genesis_inspector_organism(session,organism,organismName,sizeof(organismName));
        fields=genesis_inspector_select(session,organism,section);
        selected=start=0; dragging=false;
    }
    void setOrganism(int delta) {
        if (total==0) return;
        organism=static_cast<size_t>((static_cast<int>(organism)+delta+static_cast<int>(total))%static_cast<int>(total));
        selectSection();
    }
    void turnPage(int delta) {
        if (delta<0 && start>=rowsPerPage) start-=rowsPerPage;
        if (delta>0 && start+rowsPerPage<fields) start+=rowsPerPage;
        selected=start;
    }
    void writeField(double requested) {
        GenesisInspectorRow row {};
        if (!genesis_inspector_info(session,selected,&row)) return;
        const double v=std::clamp(requested,row.min,row.max);
        if (!row.action && std::abs(v-row.value)<1e-9) return;
        if (!genesis_inspector_set(session,selected,v)) { status="Invalid field value"; return; }
        fields=genesis_inspector_select(session,organism,section);
        selected=fields?std::min(selected,fields-1):0; start=selected/rowsPerPage*rowsPerPage;
        dirty=true; status="Staged edits"; invalid();
    }
    void importSample() {
        auto selector = owned(CNewFileSelector::create(getFrame(),CNewFileSelector::kSelectFile));
        if (!selector) {status="File picker unavailable"; invalid(); return;}
        selector->addFileExtension(CFileExtension("WAVE audio","wav","audio/wav"));
        selector->setTitle("Import a grain source (up to 256 KiB)");
        // A host can close or restore a project while its picker is open.
        const auto item=selected, voice=organism, version=revision;
        const auto chosenProgram=sourceProgram;
        const bool started = selector->run([self=shared(this),item,voice,version,chosenProgram](CNewFileSelector* picker) {
            if (!self->getFrame() || !self->isVisible() || !picker->getSelectedFile(0)) return;
            self->syncSource();
            if (self->revision!=version || self->sourceProgram!=chosenProgram || self->organism!=voice || self->section!=0)
                return;
            try {
                std::ifstream stream(std::filesystem::u8path(picker->getSelectedFile(0)),std::ios::binary|std::ios::ate);
                const auto length=stream.tellg();
                if (length<=0 || length>262144) {
                    self->status="WAV must be 1 byte to 256 KiB";
                } else {
                    std::vector<std::uint8_t> bytes(static_cast<size_t>(length));
                    stream.seekg(0);
                    stream.read(reinterpret_cast<char*>(bytes.data()),length);
                    if (stream && genesis_inspector_sample(self->session,item,bytes.data(),bytes.size())) {
                        self->fields=genesis_inspector_select(self->session,self->organism,0);
                        self->status="Sample staged  ·  root MIDI 60";
                        self->dirty=true;
                    } else self->status="Unsupported WAV or sample budget exceeded";
                }
            } catch (const std::exception&) { self->status="Could not open WAV"; }
            self->invalid();
        });
        if (!started) {status="File picker unavailable"; invalid();}
    }

    void change(double sign) {
        GenesisInspectorRow row {};
        if (!genesis_inspector_info(session,selected,&row)) return;
        if (row.action==2) importSample(); else writeField(row.value+sign*row.step);
    }
    void apply() {
        if (!dirty || !source) return;
        size_t len=0;
        auto bytes=genesis_inspector_bytes(session,&len);
        if (bytes && len && source->applyInspector(bytes,len)) {
            dirty=false;
            // Keep the selected tab and field when a staged patch becomes slot 1.
            sourceProgram=program(ctl); revision=genesisProgramData(&ctl).revision;
            status="Applied  ·  Undo restores previous patch";
        } else status="Apply failed  ·  previous patch retained";
        invalid();
    }

    EditController& ctl;
    GenesisProgramSource* source;
    GenesisGallery* gallery;
    void* session {};
    int sourceProgram {-1};
    uint64_t revision {};
    size_t organism {}, total {}, fields {}, start {}, selected {};
    unsigned section {}, gen {}, pop {};
    char organismName[96] {};
    std::string status, candidate;
    std::array<int,4> energies {};
    bool live {}, dirty {}, dragging {};
    double dragX {}, dragInitial {};
};

class LabSwitch final : public CView {
public:
    explicit LabSwitch(VoiceLab& lab) : CView({229,15,424,52}), lab(lab) { setWantsFocus(true); }
    void draw(CDrawContext* ctx) override {
        auto box=getViewSize(); double mid=box.getCenter().x;
        CRect left{box.left,box.top,mid,box.bottom}, right{mid,box.top,box.right,box.bottom};
        fill(ctx,box,panel); fill(ctx,lab.isVisible()?right:left,edge);
        text(ctx,left,"Perform",13.,lab.isVisible()?muted:ink,kCenterText,kBoldFace);
        text(ctx,right,"Voice lab",13.,lab.isVisible()?acid:muted,kCenterText,kBoldFace);
        setDirty(false);
    }
    void onMouseDownEvent(MouseDownEvent& e) override {
        if (!e.buttonState.isLeft())return;
        getFrame()->setFocusView(this);
        set(e.mousePosition.x>=getViewSize().getCenter().x); e.consumed=true;
        e.ignoreFollowUpMoveAndUpEvents(true);
    }
    void onKeyboardEvent(KeyboardEvent& e) override {
        if(e.type!=EventType::KeyDown)return;
        if(e.virt==VirtualKey::Right)set(true);
        else if(e.virt==VirtualKey::Left)set(false);
        else return;
        e.consumed=true;
    }
private:
    void set(bool enabled){lab.openLab(enabled);invalid();}
    VoiceLab& lab;
};
