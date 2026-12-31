#pragma once
// PPOnlineWii.mk gives both; these are for the host tests.
#ifndef WII_VERSION
#define WII_VERSION "0.0.0"
#endif
#ifndef WII_NETCODE
#define WII_NETCODE 2
#endif
#define WII_TEXT2(x) #x
#define WII_TEXT(x) WII_TEXT2(x)
#define WII_NETCODE_TEXT WII_TEXT(WII_NETCODE)
