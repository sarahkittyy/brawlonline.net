#pragma once
#include <enet/enet.h>
// ENet stays in the plugin, the block calls it through these.
namespace wii { namespace roomsCode {
struct EnetCalls {
    decltype(&enet_host_create) hostCreate; decltype(&enet_host_destroy) hostDestroy; decltype(&enet_host_connect) hostConnect;
    decltype(&enet_host_service) hostService; decltype(&enet_packet_create) packetCreate; decltype(&enet_packet_destroy) packetDestroy;
    decltype(&enet_peer_send) peerSend; decltype(&enet_peer_timeout) peerTimeout; decltype(&enet_peer_disconnect) peerDisconnect;
};
} }
