#pragma once
#include <stdint.h>
#include <string.h>
#include <mbedtls/sha256.h>
#include <mbedtls/ecdsa.h>
#include "release_key.h"
namespace wire {
using Byte=unsigned char;
// Includes the 64-byte release signature. Header and MAC are separate.
constexpr unsigned Max=4*1024*1024;
inline void store(Byte* p,uint32_t x) {
    p[0]=x>>24; p[1]=x>>16; p[2]=x>>8; p[3]=x;
}
inline uint32_t load(const Byte* p) {
    return uint32_t(p[0])<<24 | uint32_t(p[1])<<16 | uint32_t(p[2])<<8 | p[3];
}
inline bool mac(const Byte* key,const Byte* msg,unsigned n,Byte* out) {
    Byte pad[64],inner[32];
    mbedtls_sha256_context ctx;
    mbedtls_sha256_init(&ctx);
    bool ok=true;
    for(int pass=0;pass<2;++pass) {
        for(int j=0;j<64;++j) pad[j]=(j<32?key[j]:0)^(pass?0x5c:0x36);
        if(mbedtls_sha256_starts_ret(&ctx,0) ||
           mbedtls_sha256_update_ret(&ctx,pad,64) ||
           mbedtls_sha256_update_ret(&ctx,pass?inner:msg,pass?32:n) ||
           mbedtls_sha256_finish_ret(&ctx,pass?out:inner)) { ok=false; break; }
    }
    mbedtls_sha256_free(&ctx);
    return ok;
}
// Verify the product identifier, version and exact executable bytes
// with the pinned release key (release_key.h).
inline bool signedBuild(const Byte* reply,unsigned n,unsigned current,bool game=false) {
    if(n<64+256 || n>Max || load(reply+16)!=n || load(reply+4)<=current) return false;
    Byte prefix[8]={'B','W','C','1'},hash[32];
    if(game) prefix[2]='G';
    memcpy(prefix+4,reply+4,4);
    mbedtls_sha256_context ctx;
    mbedtls_sha256_init(&ctx);
    bool ok=!mbedtls_sha256_starts_ret(&ctx,0) &&
            !mbedtls_sha256_update_ret(&ctx,prefix,sizeof prefix) &&
            !mbedtls_sha256_update_ret(&ctx,reply+84,n-64) &&
            !mbedtls_sha256_finish_ret(&ctx,hash);
    mbedtls_sha256_free(&ctx);
    if(!ok) return false;
    mbedtls_ecp_group group;
    mbedtls_ecp_point pub;
    mbedtls_mpi r,s;
    mbedtls_ecp_group_init(&group);
    mbedtls_ecp_point_init(&pub);
    mbedtls_mpi_init(&r);
    mbedtls_mpi_init(&s);
    ok=!mbedtls_ecp_group_load(&group,MBEDTLS_ECP_DP_SECP256R1) &&
       !mbedtls_ecp_point_read_binary(&group,&pub,ReleasePublic,sizeof ReleasePublic) &&
       !mbedtls_ecp_check_pubkey(&group,&pub) &&
       !mbedtls_mpi_read_binary(&r,reply+20,32) &&
       !mbedtls_mpi_read_binary(&s,reply+52,32) &&
       !mbedtls_ecdsa_verify(&group,hash,sizeof hash,&pub,&r,&s);
    mbedtls_mpi_free(&s);
    mbedtls_mpi_free(&r);
    mbedtls_ecp_point_free(&pub);
    mbedtls_ecp_group_free(&group);
    return ok;
}
inline bool valid(const Byte* key,const Byte* msg,unsigned n) {
    Byte expected[32];
    if(!mac(key,msg,n,expected)) return false;
    unsigned diff=0;
    for(unsigned i=0;i<32;++i) diff|=expected[i]^msg[n+i];
    return !diff;
}
}
