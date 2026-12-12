#include "../clip.hpp"
#include <cassert>
#include <iostream>
#include <arpa/inet.h>
#include <unistd.h>

using namespace cb;

static void rejects(auto operation) {
    try { operation(); }
    catch (const std::runtime_error&) { return; }
    throw std::runtime_error("Invalid input accepted");
}

static string readBytes(size_t size) {
    string data(size, 0);
    check(bool(std::cin.read(data.data(), size)));
    return data;
}

static void checkClipboardChanges(const Clip& image) {
    Sync sync;
    auto summary = image.message(false);
    auto payload = image.message(true);
    int requests = 0;
    auto send = [&](Type t, Message m) {
        assert(t == fetch && Fields(m.data).value[1] == image.hash);
        ++requests;
    };
    auto unexpected = [](const Clip&) -> bool {
        throw std::runtime_error("Stale clipboard data was applied");
    };
    sync.receive(offer, Fields(summary.data), send, unexpected);
    sync.receive(offer, Fields(summary.data), send, unexpected);
    assert(requests == 1);
    sync.changed(Clip("new copy", 0, 0, Clock::now() - 10s));
    sync.receive(content, Fields(payload.data), send, unexpected);
    assert(sync.local->data == "new copy");
    sync.changed(image);
    assert(!sync.publish(Fields(summary.data)));
    sync.receive(offer, Fields(summary.data), send, unexpected);
    assert(requests == 1);
    sync.changed(Clip("just copied"));
    sync.receive(offer, Fields(summary.data), send, unexpected);
    assert(requests == 1);
}

int main(int argc, char** argv) {
    assert(argc == 2);
    int fd = socket(AF_INET, SOCK_STREAM, 0);
    sockaddr_in target{};
    target.sin_family = AF_INET;
    target.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    target.sin_port = htons(std::stoi(argv[1]));
    check(connect(fd, reinterpret_cast<sockaddr*>(&target), sizeof(target)) == 0);
    check(dup2(fd, STDIN_FILENO) >= 0 && dup2(fd, STDOUT_FILENO) >= 0);
    close(fd);
    check(sodium_init() >= 0);
    rejects([] { Header::parse(Header::encode(content, limit + 1025), false); });
    rejects([] { Header::parse(Header::encode(offer, 15), false); });
    rejects([] { Header::parse(Header::encode(hello, 13), true); });
    rejects([] { Fields("\x08\x80"); });
    rejects([] { Fields("\x0a\x02x"); });
    rejects([] { Fields("\x08\x01\x08\x02"); });
    rejects([] { Fields(string(11, '\xff')); });
    assert(!validImage(UINT64_MAX, 2) && !validImage(1, UINT64_MAX));
    assert(!Clip::newer(0, 3000) && Clip::newer(0, 3001));
    Clip image(string("\xff\0\0\xff\0\xff\0\xff", 8), 2, 1);
    assert(image.hash == "c30a940b79d822dea1901cc020265a65ca08f977bc7fddbbcde060ba7084119a");
    checkClipboardChanges(image);
    auto bad = image.message(true);
    bad.data.back() ^= 1;
    rejects([&] { Clip::decode(Fields(bad.data)); });
    Identity self;
    self.id = "20e54ad2-ac37-4e2f-9db0-538327dff317";
    Secret<32> seed;
    randombytes_buf(seed.data.data(), 32);
    self.load(seed.data.data());
    Channel channel;
    std::cout << channel.start(self, "Windows 测试") << std::flush;
    auto ack = readBytes(Header::parse(readBytes(6), true).size);
    auto invalid = ack;
    auto index = Fields(invalid).value[10].data() - invalid.data();
    invalid[index] = invalid[index] == '0' ? '1' : '0';
    rejects([&] { channel.accept(Fields(invalid), self.id); });
    auto peer = channel.accept(Fields(ack), self.id);
    auto changed = peer;
    changed.key[0] ^= 1;
    assert(peer.matches(peer) && !peer.matches(changed));

    auto send = [&](Type t, Message m) {
        auto body = channel.seal(t, std::move(m));
        std::cout << Header::encode(t, body.size()) << body << std::flush;
    };
    Sync sync;
    auto receive = [&](Type expected) {
        auto h = Header::parse(readBytes(6), false);
        assert(h.type == expected);
        auto data = readBytes(h.size);
        auto copy = data;
        rejects([&] { channel.open(h.type == content ? offer : content, copy); });
        channel.open(h.type, data);
        sync.receive(h.type, Fields(data), send, [](const Clip&) { return true; });
    };
    send(content, Clip("Windows 你好 🌍").message(true));
    receive(content);
    assert(sync.local && sync.local->data == "Mac 你好 🌏");
    sync.changed(image);
    send(offer, image.message(false));
    receive(fetch);
    sync.changed(std::nullopt);
    receive(offer);
    receive(content);
    assert(sync.local && sync.local->width == 1 && sync.local->height == 2);
    assert(sync.local->data == string("\x01\x02\x03\x40\x07\x08\x09\xff", 8));
    sync.changed(std::nullopt);
    send(content, Clip(string(1 << 20, 'A')).message(true));
    receive(content);
    assert(sync.local && sync.local->data == string(1 << 20, 'A'));
    receive(heartbeat);
    send(heartbeat, {});
}
