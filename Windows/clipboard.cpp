#include "windows.hpp"
#include <wincodec.h>
#include <wrl/client.h>

namespace cb {
using Microsoft::WRL::ComPtr;
namespace {
struct Board {
    explicit Board(HWND owner) {
        for (int i = 0; i < 6; ++i) {
            if (OpenClipboard(owner)) return;
            Sleep(15);
        }
        throw std::runtime_error("剪贴板正被其他应用占用");
    }
    ~Board() { CloseClipboard(); }
};
struct Locked {
    HGLOBAL block;
    void* data;
    explicit Locked(HGLOBAL h) : block(h), data(GlobalLock(h)) { check(data, "无法读取剪贴板数据"); }
    ~Locked() { GlobalUnlock(block); }
};
struct Transfer {
    HGLOBAL data;
    explicit Transfer(size_t size) : data(GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, size)) {
        check(data, "内存不足");
    }
    ~Transfer() { if (data) GlobalFree(data); }
    bool put(UINT type) {
        if (!SetClipboardData(type, data)) return false;
        data = nullptr; // Windows owns it from here.
        return true;
    }
};
UINT pngFormat() {
    static const auto id = RegisterClipboardFormatW(L"PNG");
    check(id != 0);
    return id;
}
bool excluded() {
    if (IsClipboardFormatAvailable(CF_HDROP) ||
        IsClipboardFormatAvailable(RegisterClipboardFormatW(L"ExcludeClipboardContentFromMonitorProcessing"))) return true;
    for (auto name : {L"CanUploadToCloudClipboard", L"CanIncludeInClipboardHistory"}) {
        auto id = RegisterClipboardFormatW(name);
        if (!IsClipboardFormatAvailable(id)) continue;
        auto block = GetClipboardData(id);
        if (!block || GlobalSize(block) < sizeof(DWORD) || !*static_cast<DWORD*>(Locked(block).data)) return true;
    }
    return false;
}

void wic(HRESULT hr) { check(SUCCEEDED(hr), "Windows 无法转换图片"); }
ComPtr<IWICImagingFactory> factory() {
    ComPtr<IWICImagingFactory> result;
    wic(CoCreateInstance(CLSID_WICImagingFactory, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&result)));
    return result;
}

string pixels(IWICBitmapSource* source, IWICImagingFactory* codec, UINT& w, UINT& h) {
    wic(source->GetSize(&w, &h));
    check(validImage(w, h), "图片展开后超过 128 MiB");
    ComPtr<IWICFormatConverter> converter;
    wic(codec->CreateFormatConverter(&converter));
    wic(converter->Initialize(source, GUID_WICPixelFormat32bppRGBA, WICBitmapDitherTypeNone,
                              nullptr, 0, WICBitmapPaletteTypeCustom));
    string result(w * h * 4, 0);
    wic(converter->CopyPixels(nullptr, w * 4, UINT(result.size()), writable(result)));
    return result;
}

string decodePNG(string& raw, UINT& w, UINT& h) {
    auto codec = factory();
    ComPtr<IWICStream> stream;
    wic(codec->CreateStream(&stream));
    wic(stream->InitializeFromMemory(writable(raw), DWORD(raw.size())));
    ComPtr<IWICBitmapDecoder> decoder;
    wic(codec->CreateDecoder(GUID_ContainerFormatPng, nullptr, &decoder));
    wic(decoder->Initialize(stream.Get(), WICDecodeMetadataCacheOnDemand));
    ComPtr<IWICBitmapFrameDecode> frame;
    wic(decoder->GetFrame(0, &frame));
    return pixels(frame.Get(), codec.Get(), w, h);
}

void encodePNG(const Clip& clip, Byte* bgra, Transfer& png) {
    auto codec = factory();
    ComPtr<IStream> stream;
    wic(CreateStreamOnHGlobal(nullptr, TRUE, &stream));
    ComPtr<IWICBitmapEncoder> encoder;
    wic(codec->CreateEncoder(GUID_ContainerFormatPng, nullptr, &encoder));
    wic(encoder->Initialize(stream.Get(), WICBitmapEncoderNoCache));
    ComPtr<IWICBitmapFrameEncode> frame;
    wic(encoder->CreateNewFrame(&frame, nullptr));
    wic(frame->Initialize(nullptr));
    wic(frame->SetSize(clip.width, clip.height));
    auto format = GUID_WICPixelFormat32bppBGRA;
    wic(frame->SetPixelFormat(&format));
    check(IsEqualGUID(format, GUID_WICPixelFormat32bppBGRA));
    wic(frame->WritePixels(clip.height, clip.width * 4, UINT(clip.data.size()), bgra));
    wic(frame->Commit());
    wic(encoder->Commit());
    HGLOBAL data;
    wic(GetHGlobalFromStream(stream.Get(), &data));
    auto size = GlobalSize(data);
    auto resized = GlobalReAlloc(png.data, size, GMEM_MOVEABLE);
    check(resized != nullptr, "图片内存不足");
    png.data = resized;
    memcpy(Locked(png.data).data, Locked(data).data, size);
}
}

std::optional<Clip> snapshot(HWND owner, DWORD& revision, ULONGLONG lastCopy) {
    UINT w = 0, h = 0;
    string data;
    bool png = false;
    auto at = Clock::now() - std::chrono::milliseconds(GetTickCount64() - lastCopy);
    {
        Board lock(owner);
        revision = GetClipboardSequenceNumber();
        if (excluded()) return {};
        if (IsClipboardFormatAvailable(CF_UNICODETEXT)) {
            HANDLE block = GetClipboardData(CF_UNICODETEXT);
            auto count = GlobalSize(block) / sizeof(wchar_t);
            check(count && count <= limit + 1, "文本过大或无法读取");
            Locked text(block);
            auto chars = static_cast<const wchar_t*>(text.data);
            auto n = wcsnlen(chars, count);
            if (!n) return {};
            check(n < count);
            data = utf8({chars, n});
        } else if (IsClipboardFormatAvailable(pngFormat())) {
            HANDLE block = GetClipboardData(pngFormat());
            auto size = GlobalSize(block);
            check(size && size <= limit + 1024 * 1024, "PNG 图片过大或无法读取");
            data.assign(static_cast<const char*>(Locked(block).data), size);
            png = true;
        } else if (IsClipboardFormatAvailable(CF_BITMAP)) {
            auto bitmap = static_cast<HBITMAP>(GetClipboardData(CF_BITMAP));
            BITMAP info{};
            check(bitmap && GetObjectW(bitmap, sizeof(info), &info) && validImage(info.bmWidth, info.bmHeight),
                  "无效位图或展开后超过 128 MiB");
            auto codec = factory();
            ComPtr<IWICBitmap> source;
            wic(codec->CreateBitmapFromHBITMAP(bitmap, nullptr, WICBitmapIgnoreAlpha, &source));
            data = pixels(source.Get(), codec.Get(), w, h);
        } else return {};
        revision = GetClipboardSequenceNumber();
    }
    if (png) data = decodePNG(data, w, h);
    return Clip(std::move(data), w, h, at);
}

bool paste(Session& session, unsigned generation, DWORD& revision, const Clip& clip) {
    auto text = clip.width ? wstring() : wide(clip.data);
    Transfer main(clip.width ? sizeof(BITMAPV5HEADER) + clip.data.size() : (text.size() + 1) * sizeof(wchar_t));
    std::optional<Transfer> png;
    {
        Locked locked(main.data);
        if (!clip.width) memcpy(locked.data, text.c_str(), (text.size() + 1) * sizeof(wchar_t));
        else {
            auto header = static_cast<BITMAPV5HEADER*>(locked.data);
            header->bV5Size = sizeof(*header);
            header->bV5Width = LONG(clip.width);
            header->bV5Height = -LONG(clip.height);
            header->bV5Planes = 1;
            header->bV5BitCount = 32;
            header->bV5Compression = BI_BITFIELDS;
            header->bV5SizeImage = DWORD(clip.data.size());
            header->bV5RedMask = 0xff0000;
            header->bV5GreenMask = 0xff00;
            header->bV5BlueMask = 0xff;
            header->bV5AlphaMask = 0xff000000;
            header->bV5CSType = 0x73524742; // LCS_sRGB
            header->bV5Intent = LCS_GM_IMAGES;
            auto dst = reinterpret_cast<Byte*>(header + 1);
            memcpy(dst, clip.data.data(), clip.data.size());
            for (size_t i = 0; i < clip.data.size(); i += 4) std::swap(dst[i], dst[i + 2]);
            png.emplace(1);
            encodePNG(clip, dst, *png);
            pngFormat();
        }
    }
    Board lock(session.owner);
    if (session.cancelled || session.paused || generation != session.generation ||
        GetClipboardSequenceNumber() != revision) return false;
    check(EmptyClipboard(), "无法清空剪贴板");
    bool stored = png && png->put(pngFormat());
    check(main.put(clip.width ? CF_DIBV5 : CF_UNICODETEXT) || stored, "无法写入剪贴板");
    revision = GetClipboardSequenceNumber();
    return true;
}
}
