#include "../clip.hpp"
#include "../peers.hpp"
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
    SnapshotCache cache;
    uint32_t revision = 0;
    int reads = 0;
    auto read = [&]() -> std::optional<Clip> { ++reads; revision = 1; return image; };
    auto first = cache.read(1, revision, read);
    auto second = cache.read(1, revision, read);
    assert(first == second && reads == 1);
    std::weak_ptr<const Clip> weak = first;
    first.reset();
    second.reset();
    assert(weak.expired());
    auto third = cache.read(1, revision, read);
    auto fourth = cache.read(2, revision, read);
    assert(third != fourth && reads == 3);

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

static void testDevices() {
    Peer a{"10000000-0000-0000-0000-000000000001", "一号", {}};
    Peer b{"20000000-0000-0000-0000-000000000002", "二号", {}};
    b.key[1] = 2;
    Message old;
    old.add(1, a.id); old.add(2, a.name); old.add(3, hex(a.key)); old.add(4, "mac.local");
    auto devices = decodeDevices({}, old.data);
    assert(devices.size() == 1 && devices.at(a.id).address == "mac.local");
    devices.at(a.id).syncing = false;
    devices.emplace(b.id, Device{b, "192.0.2.5", false, true});
    auto saved = encodeDevices(devices);
    devices = decodeDevices(saved);
    assert(devices.size() == 2 && !devices.at(a.id).syncing && devices.at(a.id).automatic);
    assert(devices.at(b.id).syncing && !devices.at(b.id).automatic && devices.at(b.id).peer.matches(b));
    Policy policy;
    assert(policy.shouldDial(devices.at(a.id)) && !policy.shouldDial(devices.at(b.id)));
    policy.disconnected.insert(a.id);
    assert(!policy.shouldDial(devices.at(a.id)) && !policy.permits(a.id, "ip", true, false));
    assert(policy.permits(b.id, "ip", true, false) && policy.permits(a.id, "ip", true, true));
    policy.rejectedHosts.insert("ip");
    assert(!policy.permits(b.id, "ip", false, false) && policy.permits(b.id, "ip", true, false));
    assert(Policy::replaceDial(b.id, a.id, true, false, false));
    assert(!Policy::replaceDial(a.id, b.id, true, false, false));
    assert(!Policy::replaceDial(b.id, a.id, true, false, true));
    devices.erase(a.id);
    assert(decodeDevices(encodeDevices(devices), old.data).size() == 1);
    assert(decodeDevices(encodeDevices({}), old.data).empty());
    rejects([&] { decodeDevices(saved.substr(0, saved.size() - 1)); });
    rejects([&] { decodeDevices(saved + saved.substr(4)); });
}

int main(int argc, char** argv) {
    testDevices();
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

    // A second independent session, with Swift initiating this handshake.
    Channel responder(true);
    auto helloPacket = readBytes(Header::parse(readBytes(6), true, true).size);
    auto sender = responder.accept(Fields(helloPacket), self.id);
    assert(sender.id != peer.id);
    std::cout << responder.start(self, "Windows 测试") << std::flush;
    auto header = Header::parse(readBytes(6), false);
    auto body = readBytes(header.size);
    rejects([&] { auto other = body; channel.open(header.type, other); });
    responder.open(header.type, body);
    assert(Clip::decode(Fields(body)).data == "第二台 Mac");
    // Keep the first channel alive while the second has a different nonce sequence.
    send(heartbeat, {});
    auto replyData = responder.seal(content, Clip("入站双向同步").message(true));
    std::cout << Header::encode(content, replyData.size()) << replyData << std::flush;
}
