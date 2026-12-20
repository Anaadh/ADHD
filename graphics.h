#pragma once
#include "session.h"
#include <d3d11.h>
#include <dxgi1_3.h>
#include <d2d1_1.h>
#include <dwrite_3.h>
#include <filesystem>
#include <dwmapi.h>
#include <wrl/client.h>
#include <cmath>
#include <fstream>
using Microsoft::WRL::ComPtr;
using namespace D2D1;
using RGB8 = GhosttyColorRgb;
inline unsigned rgb(RGB8 c){return c.r*65536u+c.g*256u+c.b;}

struct Graphics {
    ComPtr<ID3D11Device> gpu;
    ComPtr<IDXGISwapChain1> swap;
    ComPtr<ID2D1DeviceContext> dc;
    ComPtr<ID2D1Bitmap1> target, page, previous;
    ComPtr<ID2D1SolidColorBrush> brush;
    ComPtr<IDWriteFactory> dw;
    ComPtr<IDWriteTextFormat> font[4], label, miniFont;
    ComPtr<IDWriteFontCollection1> collection;
    std::wstring family;
    void loadFonts(){
        wchar_t path[32768]{};
        GetModuleFileNameW(nullptr,path,32768);
        auto dir=std::filesystem::path(path).parent_path()/L"fonts";
        ComPtr<IDWriteFactory5> modern;
        check(dw.As(&modern));
        ComPtr<IDWriteFontSetBuilder1> builder;
        check(modern->CreateFontSetBuilder(&builder));
        for(auto weight:{L"Regular",L"Bold",L"Italic",L"BoldItalic"}){
            auto filename=dir/(std::wstring(L"JetBrainsMonoNLNerdFontMono-")+weight+L".ttf");
            ComPtr<IDWriteFontFile> file;
            check(dw->CreateFontFileReference(filename.c_str(),nullptr,&file));
            check(builder->AddFontFile(file.Get()));
        }
        ComPtr<IDWriteFontSet> set;
        check(builder->CreateFontSet(&set));
        check(modern->CreateFontCollectionFromFontSet(set.Get(),&collection));
        ComPtr<IDWriteFontFamily1> first;
        check(collection->GetFontFamily(0,&first));
        ComPtr<IDWriteLocalizedStrings> names;
        check(first->GetFamilyNames(&names));
        wchar_t name[256]{};
        check(names->GetString(0,name,256));
        family=name;
    }
    int width{},height{},cw=10,ch=22,pad=16,foot=34,head=0; // head: tab strip on top
    int dock=0;   // pixels kept free beside the grid for a docked pane
    int shiftX=0; // the grid moves right by this much when the video sits on the left
    bool software=false;
    // Signals when the swap chain can take another frame: one per vblank.
    HANDLE frameWait=nullptr;
    static constexpr UINT swapFlags=DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT;
    ~Graphics(){if(frameWait)CloseHandle(frameWait);}
    static int refreshRate(HWND hwnd){
        MONITORINFOEXW info{}; info.cbSize=sizeof(info);
        DEVMODEW mode{}; mode.dmSize=sizeof(mode);
        if(GetMonitorInfoW(MonitorFromWindow(hwnd,MONITOR_DEFAULTTONEAREST),&info) &&
           EnumDisplaySettingsW(info.szDevice,ENUM_CURRENT_SETTINGS,&mode) && mode.dmDisplayFrequency>1)
            return int(mode.dmDisplayFrequency);
        return 60;
    }
    COORD grid() const {
        return {short(std::max(2,(width-2*pad-dock)/cw)), short(std::max(1,(height-head-pad-foot)/ch))};
    }
    void init(HWND hwnd) {
        auto create=[&](D3D_DRIVER_TYPE type){
            return D3D11CreateDevice(nullptr,type,nullptr,D3D11_CREATE_DEVICE_BGRA_SUPPORT,nullptr,0,
                                     D3D11_SDK_VERSION,&gpu,nullptr,nullptr);
        };
        if(FAILED(create(D3D_DRIVER_TYPE_HARDWARE))) {
            software=true;
            check(create(D3D_DRIVER_TYPE_WARP));
        }
        ComPtr<IDXGIDevice1> dx;
        check(gpu.As(&dx));
        dx->SetMaximumFrameLatency(1);
        ComPtr<IDXGIAdapter> adapter;
        check(dx->GetAdapter(&adapter));
        ComPtr<IDXGIFactory2> factory;
        check(adapter->GetParent(IID_PPV_ARGS(&factory)));
        DXGI_SWAP_CHAIN_DESC1 desc{};
        desc.Format=DXGI_FORMAT_B8G8R8A8_UNORM;
        desc.SampleDesc.Count=1;
        desc.BufferUsage=DXGI_USAGE_RENDER_TARGET_OUTPUT;
        desc.BufferCount=2;
        desc.SwapEffect=DXGI_SWAP_EFFECT_FLIP_DISCARD;
        desc.Flags=swapFlags;
        check(factory->CreateSwapChainForHwnd(gpu.Get(),hwnd,&desc,nullptr,nullptr,&swap));
        ComPtr<IDXGISwapChain2> waitable;
        check(swap.As(&waitable));
        check(waitable->SetMaximumFrameLatency(1));
        frameWait=waitable->GetFrameLatencyWaitableObject();
        factory->MakeWindowAssociation(hwnd,DXGI_MWA_NO_ALT_ENTER);
        ComPtr<ID2D1Device> device;
        check(D2D1CreateDevice(dx.Get(),nullptr,&device));
        check(device->CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE,&dc));
        dc->SetDpi(96,96);
        dc->SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        check(dc->CreateSolidColorBrush(ColorF(0u),&brush));
        check(DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED,__uuidof(IDWriteFactory),
                                  reinterpret_cast<IUnknown**>(dw.GetAddressOf())));
        loadFonts();
    }
    void resize(HWND hwnd,int points) {
        RECT r;
        GetClientRect(hwnd,&r);
        width=std::max(1L,r.right); height=std::max(1L,r.bottom);
        float scale=GetDpiForWindow(hwnd)/96.f;
        cw=std::max(5,int(std::round(points*scale*.6f)));
        ch=int(std::round(cw*2.23f)); pad=int(20*scale); foot=int(60*scale); head=int(34*scale);
        for(int i=0;i<6;i++){
            auto& f=i==5?miniFont:i==4?label:font[i];
            f.Reset();
            check(dw->CreateTextFormat(i==4?L"Segoe UI":family.c_str(),i==4?nullptr:collection.Get(),
              i==4?DWRITE_FONT_WEIGHT_SEMI_BOLD:i&1?DWRITE_FONT_WEIGHT_BOLD:DWRITE_FONT_WEIGHT_NORMAL,
              i&2?DWRITE_FONT_STYLE_ITALIC:DWRITE_FONT_STYLE_NORMAL,DWRITE_FONT_STRETCH_NORMAL,
              i==4?13*scale:i==5?11.5f*scale:cw/.6f,L"en-us",&f));
            f->SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            f->SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
        }
        dc->SetTarget(nullptr);
        target.Reset(); page.Reset(); previous.Reset();
        check(swap->ResizeBuffers(0,width,height,DXGI_FORMAT_UNKNOWN,swapFlags));
        ComPtr<IDXGISurface> surface;
        check(swap->GetBuffer(0,IID_PPV_ARGS(&surface)));
        auto props=BitmapProperties1(D2D1_BITMAP_OPTIONS_TARGET|D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                        PixelFormat(DXGI_FORMAT_B8G8R8A8_UNORM,D2D1_ALPHA_MODE_IGNORE));
        check(dc->CreateBitmapFromDxgiSurface(surface.Get(),&props,&target));
        props.bitmapOptions=D2D1_BITMAP_OPTIONS_TARGET;
        check(dc->CreateBitmap(SizeU(width,height),nullptr,0,&props,&page));
        check(dc->CreateBitmap(SizeU(width,height),nullptr,0,&props,&previous));
    }
    void rect(float x,float y,float w,float h,unsigned color,float alpha=1){
        brush->SetColor(ColorF(color,alpha));
        dc->FillRectangle(RectF(x,y,x+w,y+h),brush.Get());
    }
    void text(std::wstring_view str,float x,float y,float w,float h,unsigned color,int style=0,float alpha=1){
        brush->SetColor(ColorF(color,alpha));
        dc->DrawTextW(str.data(),UINT32(str.size()),style==5?miniFont.Get():style==4?label.Get():font[style].Get(),
                      RectF(x,y,x+w,y+h),brush.Get(),D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT);
    }
    struct Ink {unsigned fg,bg;int style;};
    std::vector<Ink> inks;
    std::vector<std::wstring> lines;
    GhosttyRenderStateCursor cursor{sizeof(cursor)};
    unsigned background=0x0d1017;

    template<class Notify>
    void update(Session& s,bool full,bool capture,int shifted,Notify notify) {
        vt(ghostty_render_state_update(s.state,s.term));
        GhosttyRenderStateColors colors{sizeof(colors)};
        vt(ghostty_render_state_get(s.state,GHOSTTY_RENDER_STATE_DATA_COLORS,&colors));
        vt(ghostty_render_state_get(s.state,GHOSTTY_RENDER_STATE_DATA_CURSOR,&cursor));
        vt(ghostty_render_state_get(s.state,GHOSTTY_RENDER_STATE_DATA_ROW_ITERATOR,&s.iter));
        if(capture) check(previous->CopyFromBitmap(nullptr,page.Get(),nullptr));
        background=rgb(colors.background);
        dc->SetTarget(page.Get());
        dc->BeginDraw();
        if(full) {
            dc->Clear(ColorF(background));
            lines.assign(grid().X*grid().Y,L"");
            inks.assign(lines.size(),{});
        }
        uint16_t y=0;
        while(full ? ghostty_render_state_row_iterator_next(s.iter)
                   : ghostty_render_state_row_iterator_next_dirty(s.iter,&y)){
            vt(ghostty_render_state_row_get(s.iter,GHOSTTY_RENDER_STATE_ROW_DATA_CELLS,&s.cells));
            float top=float(pad+y*ch);
            rect(0,top,width,ch,background);
            int x=0;
            std::wstring run;
            int start=0,lastStyle=-1;
            unsigned lastColor=0;
            auto flush=[&]{
                if(!run.empty()){
                    text(run,pad+start*cw,top,run.size()*cw,ch,lastColor,lastStyle);
                    run.clear();
                }
            };
            while(ghostty_render_state_row_cells_next(s.cells)){
                auto get=[&](GhosttyRenderStateRowCellsData k,void* out){
                    return ghostty_render_state_row_cells_get(s.cells,k,out);
                };
                GhosttyStyle st{};
                get(GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_STYLE,&st);
                RGB8 fg=colors.foreground,bg=colors.background;
                if(get(GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_FG_COLOR,&fg)!=GHOSTTY_SUCCESS) fg=colors.foreground;
                if(get(GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_BG_COLOR,&bg)!=GHOSTTY_SUCCESS) bg=colors.background;
                if(st.flags&GHOSTTY_STYLE_FLAG_INVERSE) std::swap(fg,bg);
                float left=float(pad+x*cw);
                if(rgb(bg)!=background) rect(left,top,cw,ch,rgb(bg));
                if(st.flags&GHOSTTY_STYLE_FLAG_FAINT){
                    fg={BYTE((fg.r+bg.r)/2),BYTE((fg.g+bg.g)/2),BYTE((fg.b+bg.b)/2)};
                }
                uint8_t bytes[128];
                GhosttyBuffer b{bytes,sizeof(bytes),0};
                int idx=y*grid().X+x;
                auto& cell=lines.at(idx);
                std::wstring next;
                if(!(st.flags&GHOSTTY_STYLE_FLAG_INVISIBLE) &&
                   get(GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_GRAPHEMES_UTF8,&b)==GHOSTTY_SUCCESS && b.len){
                    wchar_t buf[128];
                    int n=MultiByteToWideChar(CP_UTF8,0,(char*)bytes,int(b.len),buf,128);
                    next.assign(buf,n);
                }
                Ink ink{rgb(fg),rgb(bg),st.flags&3};
                if(!full && !cursor.password_input){
                    // Rows are visited top down. On upward scroll the matching
                    // old row is still available farther down the buffer.
                    int old=idx+shifted*grid().X;
                    bool fresh=old>=int(lines.size());
                    auto visible=[](const std::wstring& v){return !v.empty() && v!=L" ";};
                    if(fresh || lines[old]!=next){
                        if(!fresh && visible(lines[old]))notify(x,y,true,lines[old],inks[old]);
                        if(visible(next))notify(x,y,false,next,ink);
                    }
                }
                inks[idx]=ink;
                cell=std::move(next);
                int style=st.flags&3;
                bool ascii=cell.size()==1 && cell[0]<128;
                if(!ascii || style!=lastStyle || rgb(fg)!=lastColor) flush();
                if(ascii) {
                    if(run.empty()) start=x;
                    lastStyle=style; lastColor=rgb(fg); run+=cell;
                } else if(!cell.empty()) text(cell,left,top,cw*2,ch,rgb(fg),style);
                if(GHOSTTY_STYLE_UNDERLINE(st)) rect(left,top+ch-2,cw,1,rgb(fg));
                if(st.flags&GHOSTTY_STYLE_FLAG_STRIKETHROUGH) rect(left,top+ch/2,cw,1,rgb(fg));
                ++x;
            }
            flush();
            ++y;
        }
        check(dc->EndDraw());
        vt(ghostty_render_state_clean(s.state));
        dc->SetTarget(target.Get());
    }
    // Read back a test frame only when explicitly requested by the smoke test.
    void snapshot(const char* fileName="smoke.bmp") {
        ComPtr<ID3D11Texture2D> src,cpu;
        check(swap->GetBuffer(0,IID_PPV_ARGS(&src)));
        D3D11_TEXTURE2D_DESC d;
        src->GetDesc(&d);
        d.Usage=D3D11_USAGE_STAGING; d.BindFlags=0; d.MiscFlags=0;
        d.CPUAccessFlags=D3D11_CPU_ACCESS_READ;
        check(gpu->CreateTexture2D(&d,nullptr,&cpu));
        ComPtr<ID3D11DeviceContext> ctx;
        gpu->GetImmediateContext(&ctx);
        ctx->CopyResource(cpu.Get(),src.Get());
        D3D11_MAPPED_SUBRESOURCE data{};
        check(ctx->Map(cpu.Get(),0,D3D11_MAP_READ,0,&data));
        BITMAPFILEHEADER file{0x4d42,DWORD(54+width*height*4),0,0,54};
        BITMAPINFOHEADER info{40,width,-height,1,32,BI_RGB};
        std::ofstream out(fileName,std::ios::binary);
        out.write((char*)&file,sizeof(file)).write((char*)&info,sizeof(info));
        for(int i=0;i<height;i++)out.write((char*)data.pData+i*data.RowPitch,width*4);
        ctx->Unmap(cpu.Get(),0);
    }
};





