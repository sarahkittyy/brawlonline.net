#pragma once
// Minimal ENet platform header. Supplied only to the five ENet units and adapter.
typedef int ENetSocket;
typedef int ENetSocketSet;
#define ENET_SOCKET_NULL -1
#define ENET_CALLBACK
#define ENET_API extern
typedef struct { void* data; size_t dataLength; } ENetBuffer;
#if __BYTE_ORDER__ == __ORDER_BIG_ENDIAN__
#define ENET_HOST_TO_NET_16(x) (x)
#define ENET_HOST_TO_NET_32(x) (x)
#else
#define ENET_HOST_TO_NET_16(x) __builtin_bswap16(x)
#define ENET_HOST_TO_NET_32(x) __builtin_bswap32(x)
#endif
#define ENET_NET_TO_HOST_16 ENET_HOST_TO_NET_16
#define ENET_NET_TO_HOST_32 ENET_HOST_TO_NET_32
