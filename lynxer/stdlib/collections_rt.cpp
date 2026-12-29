#include <cstdint>
#include <cstdlib>
#include <deque>
#include <list>
#include <string>
#include <map>
#include <set>
#include <vector>
#include <queue>
#include <functional>
#include <utility>

using RegisterFunction = int (*)(const char*, const char*, const char*);
using RegisterConstant = int (*)(const char*, std::int64_t);
using RegisterType = int (*)(const char*, const char*);

struct Tagged {
    enum Kind : std::int64_t { INT = 0, STR = 1, FLOAT = 2, BOOL = 3 } kind = INT;
    std::int64_t i = 0;
    double f = 0.0;
    std::string s;
};

static Tagged makeInt(std::int64_t v){ Tagged t; t.kind=Tagged::INT; t.i=v; return t; }
static Tagged makeStr(const char* v){ Tagged t; t.kind=Tagged::STR; t.s = v? v:""; return t; }
static Tagged makeFloat(double v){ Tagged t; t.kind=Tagged::FLOAT; t.f=v; return t; }
static Tagged makeBool(std::int64_t v){ Tagged t; t.kind=Tagged::BOOL; t.i = v?1:0; return t; }

static std::int64_t nextId = 1;
static std::map<std::int64_t, std::map<std::string, Tagged>> g_maps;
static std::map<std::int64_t, std::set<std::string>> g_sets;
static std::map<std::int64_t, std::deque<Tagged>> g_deques;
static std::map<std::int64_t, std::priority_queue<std::int64_t, std::vector<std::int64_t>, std::greater<std::int64_t>>> g_heaps;
struct LNode { Tagged v; };
static std::map<std::int64_t, std::list<LNode>> g_lists;

static const char* stable(const std::string& s){ thread_local std::string out; out=s; return out.c_str(); }
static const char* stable_c(const char* s){ return s? s : ""; }
static std::string keyFromInt(std::int64_t v){ return "i:" + std::to_string(v); }
static std::string keyFromFloat(double v){ return "f:" + std::to_string(v); }
static std::string keyFromBool(std::int64_t v){ return std::string("b:") + (v?"1":"0"); }

extern "C" {

// HashMap (string key -> tagged value)
std::int64_t lynx_collectionsRtMapNew(void){ auto id=nextId++; g_maps[id]={}; return id; }
std::int64_t lynx_collectionsRtMapFree(std::int64_t id){ return g_maps.erase(id)>0; }
std::int64_t lynx_collectionsRtMapSize(std::int64_t id){ auto it=g_maps.find(id); return it==g_maps.end()?0:(std::int64_t)it->second.size(); }
std::int64_t lynx_collectionsRtMapHas(std::int64_t id, const char* key){ auto it=g_maps.find(id); if(it==g_maps.end()) return 0; return it->second.find(key?key:"")!=it->second.end(); }
std::int64_t lynx_collectionsRtMapDelete(std::int64_t id, const char* key){ auto it=g_maps.find(id); if(it==g_maps.end()) return 0; return it->second.erase(key?key:"")>0; }
std::int64_t lynx_collectionsRtMapClear(std::int64_t id){ auto it=g_maps.find(id); if(it==g_maps.end()) return 0; it->second.clear(); return 1; }
std::int64_t lynx_collectionsRtMapSetInt(std::int64_t id, const char* key, std::int64_t v){ auto it=g_maps.find(id); if(it==g_maps.end()) return 0; it->second[key?key:""]=makeInt(v); return 1; }
std::int64_t lynx_collectionsRtMapSetStr(std::int64_t id, const char* key, const char* v){ auto it=g_maps.find(id); if(it==g_maps.end()) return 0; it->second[key?key:""]=makeStr(v); return 1; }
std::int64_t lynx_collectionsRtMapSetFloat(std::int64_t id, const char* key, double v){ auto it=g_maps.find(id); if(it==g_maps.end()) return 0; it->second[key?key:""]=makeFloat(v); return 1; }
std::int64_t lynx_collectionsRtMapSetBool(std::int64_t id, const char* key, std::int64_t v){ auto it=g_maps.find(id); if(it==g_maps.end()) return 0; it->second[key?key:""]=makeBool(v); return 1; }
std::int64_t lynx_collectionsRtMapGetKind(std::int64_t id, const char* key){ auto it=g_maps.find(id); if(it==g_maps.end()) return -1; auto it2=it->second.find(key?key:""); if(it2==it->second.end()) return -1; return (std::int64_t)it2->second.kind; }
std::int64_t lynx_collectionsRtMapGetInt(std::int64_t id, const char* key){ auto it=g_maps.find(id); if(it==g_maps.end()) return 0; auto it2=it->second.find(key?key:""); if(it2==it->second.end()) return 0; return it2->second.i; }
const char* lynx_collectionsRtMapGetStr(std::int64_t id, const char* key){ auto it=g_maps.find(id); if(it==g_maps.end()) return stable_c(""); auto it2=it->second.find(key?key:""); if(it2==it->second.end()) return stable_c(""); return stable(it2->second.s); }
double lynx_collectionsRtMapGetFloat(std::int64_t id, const char* key){ auto it=g_maps.find(id); if(it==g_maps.end()) return 0.0; auto it2=it->second.find(key?key:""); if(it2==it->second.end()) return 0.0; return it2->second.f; }
const char* lynx_collectionsRtMapKeys(std::int64_t id){ auto it=g_maps.find(id); if(it==g_maps.end()) return stable_c(""); std::string out; bool first=true; for(auto &kv: it->second){ if(!first) out.push_back('\x1f'); out+=kv.first; first=false; } return stable(out); }
const char* lynx_collectionsRtMapKeyAt(std::int64_t id, std::int64_t index){ auto it=g_maps.find(id); if(it==g_maps.end()) return stable_c(""); if(index<0 || (size_t)index>=it->second.size()) return stable_c(""); auto it2=it->second.begin(); std::advance(it2,(size_t)index); return stable(it2->first); }


std::int64_t lynx_collectionsRtMapSetIntKeyInt(std::int64_t id, std::int64_t key, std::int64_t v){ auto it=g_maps.find(id); if(it==g_maps.end()) return 0; it->second[keyFromInt(key)]=makeInt(v); return 1; }
std::int64_t lynx_collectionsRtMapSetIntKeyStr(std::int64_t id, std::int64_t key, const char* v){ auto it=g_maps.find(id); if(it==g_maps.end()) return 0; it->second[keyFromInt(key)]=makeStr(v); return 1; }
std::int64_t lynx_collectionsRtMapSetIntKeyFloat(std::int64_t id, std::int64_t key, double v){ auto it=g_maps.find(id); if(it==g_maps.end()) return 0; it->second[keyFromInt(key)]=makeFloat(v); return 1; }
std::int64_t lynx_collectionsRtMapSetIntKeyBool(std::int64_t id, std::int64_t key, std::int64_t v){ auto it=g_maps.find(id); if(it==g_maps.end()) return 0; it->second[keyFromInt(key)]=makeBool(v); return 1; }
std::int64_t lynx_collectionsRtMapGetIntKeyInt(std::int64_t id, std::int64_t key){ auto it=g_maps.find(id); if(it==g_maps.end()) return 0; auto it2=it->second.find(keyFromInt(key)); if(it2==it->second.end()) return 0; return it2->second.i; }
const char* lynx_collectionsRtMapGetIntKeyStr(std::int64_t id, std::int64_t key){ auto it=g_maps.find(id); if(it==g_maps.end()) return stable_c(""); auto it2=it->second.find(keyFromInt(key)); if(it2==it->second.end()) return stable_c(""); return stable(it2->second.s); }
double lynx_collectionsRtMapGetIntKeyFloat(std::int64_t id, std::int64_t key){ auto it=g_maps.find(id); if(it==g_maps.end()) return 0.0; auto it2=it->second.find(keyFromInt(key)); if(it2==it->second.end()) return 0.0; return it2->second.f; }
std::int64_t lynx_collectionsRtMapHasIntKey(std::int64_t id, std::int64_t key){ auto it=g_maps.find(id); if(it==g_maps.end()) return 0; return it->second.find(keyFromInt(key))!=it->second.end(); }
std::int64_t lynx_collectionsRtMapDeleteIntKey(std::int64_t id, std::int64_t key){ auto it=g_maps.find(id); if(it==g_maps.end()) return 0; return it->second.erase(keyFromInt(key))>0; }
std::int64_t lynx_collectionsRtSetAddInt(std::int64_t id, std::int64_t v){ auto it=g_sets.find(id); if(it==g_sets.end()) return 0; return it->second.insert(keyFromInt(v)).second?1:0; }
std::int64_t lynx_collectionsRtSetHasInt(std::int64_t id, std::int64_t v){ auto it=g_sets.find(id); if(it==g_sets.end()) return 0; return it->second.count(keyFromInt(v))?1:0; }
std::int64_t lynx_collectionsRtSetDeleteInt(std::int64_t id, std::int64_t v){ auto it=g_sets.find(id); if(it==g_sets.end()) return 0; return it->second.erase(keyFromInt(v))>0; }
// HashSet (string)
std::int64_t lynx_collectionsRtSetNew(void){ auto id=nextId++; g_sets[id]={}; return id; }
std::int64_t lynx_collectionsRtSetFree(std::int64_t id){ return g_sets.erase(id)>0; }
std::int64_t lynx_collectionsRtSetSize(std::int64_t id){ auto it=g_sets.find(id); return it==g_sets.end()?0:(std::int64_t)it->second.size(); }
std::int64_t lynx_collectionsRtSetAdd(std::int64_t id, const char* v){ auto it=g_sets.find(id); if(it==g_sets.end()) return 0; return it->second.insert(v?v:"").second?1:0; }
std::int64_t lynx_collectionsRtSetHas(std::int64_t id, const char* v){ auto it=g_sets.find(id); if(it==g_sets.end()) return 0; return it->second.count(v?v:"")?1:0; }
std::int64_t lynx_collectionsRtSetDelete(std::int64_t id, const char* v){ auto it=g_sets.find(id); if(it==g_sets.end()) return 0; return it->second.erase(v?v:"")>0; }
std::int64_t lynx_collectionsRtSetClear(std::int64_t id){ auto it=g_sets.find(id); if(it==g_sets.end()) return 0; it->second.clear(); return 1; }
const char* lynx_collectionsRtSetValues(std::int64_t id){ auto it=g_sets.find(id); if(it==g_sets.end()) return stable_c(""); std::string out; bool first=true; for(auto &v: it->second){ if(!first) out.push_back('\x1f'); out+=v; first=false; } return stable(out); }

// VecDeque (tagged)
std::int64_t lynx_collectionsRtDequeNew(void){ auto id=nextId++; g_deques[id]={}; return id; }
std::int64_t lynx_collectionsRtDequeFree(std::int64_t id){ return g_deques.erase(id)>0; }
std::int64_t lynx_collectionsRtDequeSize(std::int64_t id){ auto it=g_deques.find(id); return it==g_deques.end()?0:(std::int64_t)it->second.size(); }
std::int64_t lynx_collectionsRtDequePushBackInt(std::int64_t id, std::int64_t v){ auto it=g_deques.find(id); if(it==g_deques.end()) return 0; it->second.push_back(makeInt(v)); return 1; }
std::int64_t lynx_collectionsRtDequePushFrontInt(std::int64_t id, std::int64_t v){ auto it=g_deques.find(id); if(it==g_deques.end()) return 0; it->second.push_front(makeInt(v)); return 1; }
std::int64_t lynx_collectionsRtDequePushBackStr(std::int64_t id, const char* v){ auto it=g_deques.find(id); if(it==g_deques.end()) return 0; it->second.push_back(makeStr(v)); return 1; }
std::int64_t lynx_collectionsRtDequePushFrontStr(std::int64_t id, const char* v){ auto it=g_deques.find(id); if(it==g_deques.end()) return 0; it->second.push_front(makeStr(v)); return 1; }
std::int64_t lynx_collectionsRtDequePopFrontKind(std::int64_t id){ auto it=g_deques.find(id); if(it==g_deques.end()||it->second.empty()) return -1; auto v=it->second.front(); it->second.pop_front(); return (std::int64_t)v.kind; }
std::int64_t lynx_collectionsRtDequePopBackKind(std::int64_t id){ auto it=g_deques.find(id); if(it==g_deques.end()||it->second.empty()) return -1; auto v=it->second.back(); it->second.pop_back(); return (std::int64_t)v.kind; }
static Tagged g_lastPopped;
std::int64_t lynx_collectionsRtDequePopFrontInt(std::int64_t id){ auto it=g_deques.find(id); if(it==g_deques.end()||it->second.empty()) return 0; g_lastPopped=it->second.front(); it->second.pop_front(); return g_lastPopped.i; }
std::int64_t lynx_collectionsRtDequePopBackInt(std::int64_t id){ auto it=g_deques.find(id); if(it==g_deques.end()||it->second.empty()) return 0; g_lastPopped=it->second.back(); it->second.pop_back(); return g_lastPopped.i; }
const char* lynx_collectionsRtDequePopFrontStr(std::int64_t id){ auto it=g_deques.find(id); if(it==g_deques.end()||it->second.empty()) return stable_c(""); g_lastPopped=it->second.front(); it->second.pop_front(); return stable(g_lastPopped.s); }
const char* lynx_collectionsRtDequePopBackStr(std::int64_t id){ auto it=g_deques.find(id); if(it==g_deques.end()||it->second.empty()) return stable_c(""); g_lastPopped=it->second.back(); it->second.pop_back(); return stable(g_lastPopped.s); }
std::int64_t lynx_collectionsRtDequePeekFrontInt(std::int64_t id){ auto it=g_deques.find(id); if(it==g_deques.end()||it->second.empty()) return 0; return it->second.front().i; }
std::int64_t lynx_collectionsRtDequePeekBackInt(std::int64_t id){ auto it=g_deques.find(id); if(it==g_deques.end()||it->second.empty()) return 0; return it->second.back().i; }
const char* lynx_collectionsRtDequePeekFrontStr(std::int64_t id){ auto it=g_deques.find(id); if(it==g_deques.end()||it->second.empty()) return stable_c(""); return stable(it->second.front().s); }
const char* lynx_collectionsRtDequePeekBackStr(std::int64_t id){ auto it=g_deques.find(id); if(it==g_deques.end()||it->second.empty()) return stable_c(""); return stable(it->second.back().s); }
std::int64_t lynx_collectionsRtDequePeekFrontKind(std::int64_t id){ auto it=g_deques.find(id); if(it==g_deques.end()||it->second.empty()) return -1; return (std::int64_t)it->second.front().kind; }
std::int64_t lynx_collectionsRtDequePeekBackKind(std::int64_t id){ auto it=g_deques.find(id); if(it==g_deques.end()||it->second.empty()) return -1; return (std::int64_t)it->second.back().kind; }
std::int64_t lynx_collectionsRtDequeClear(std::int64_t id){ auto it=g_deques.find(id); if(it==g_deques.end()) return 0; it->second.clear(); return 1; }

// BinaryHeap (min-heap, int64)
std::int64_t lynx_collectionsRtHeapNew(void){ auto id=nextId++; g_heaps[id]={}; return id; }
std::int64_t lynx_collectionsRtHeapFree(std::int64_t id){ return g_heaps.erase(id)>0; }
std::int64_t lynx_collectionsRtHeapSize(std::int64_t id){ auto it=g_heaps.find(id); return it==g_heaps.end()?0:(std::int64_t)it->second.size(); }
std::int64_t lynx_collectionsRtHeapPush(std::int64_t id, std::int64_t v){ auto it=g_heaps.find(id); if(it==g_heaps.end()) return 0; it->second.push(v); return 1; }
std::int64_t lynx_collectionsRtHeapPop(std::int64_t id){ auto it=g_heaps.find(id); if(it==g_heaps.end()||it->second.empty()) return 0; auto v=it->second.top(); it->second.pop(); return v; }
std::int64_t lynx_collectionsRtHeapPeek(std::int64_t id){ auto it=g_heaps.find(id); if(it==g_heaps.end()||it->second.empty()) return 0; return it->second.top(); }
std::int64_t lynx_collectionsRtHeapClear(std::int64_t id){ auto it=g_heaps.find(id); if(it==g_heaps.end()) return 0; while(!it->second.empty()) it->second.pop(); return 1; }

// LinkedList (doubly linked, tagged)
std::int64_t lynx_collectionsRtListNew(void){ auto id=nextId++; g_lists[id]={}; return id; }
std::int64_t lynx_collectionsRtListFree(std::int64_t id){ return g_lists.erase(id)>0; }
std::int64_t lynx_collectionsRtListSize(std::int64_t id){ auto it=g_lists.find(id); return it==g_lists.end()?0:(std::int64_t)it->second.size(); }
std::int64_t lynx_collectionsRtListPushBackInt(std::int64_t id, std::int64_t v){ auto it=g_lists.find(id); if(it==g_lists.end()) return 0; it->second.push_back({makeInt(v)}); return 1; }
std::int64_t lynx_collectionsRtListPushFrontInt(std::int64_t id, std::int64_t v){ auto it=g_lists.find(id); if(it==g_lists.end()) return 0; it->second.push_front({makeInt(v)}); return 1; }
std::int64_t lynx_collectionsRtListPushBackStr(std::int64_t id, const char* v){ auto it=g_lists.find(id); if(it==g_lists.end()) return 0; it->second.push_back({makeStr(v)}); return 1; }
std::int64_t lynx_collectionsRtListPushFrontStr(std::int64_t id, const char* v){ auto it=g_lists.find(id); if(it==g_lists.end()) return 0; it->second.push_front({makeStr(v)}); return 1; }
std::int64_t lynx_collectionsRtListPopFrontInt(std::int64_t id){ auto it=g_lists.find(id); if(it==g_lists.end()||it->second.empty()) return 0; auto v=it->second.front().v; it->second.pop_front(); return v.i; }
std::int64_t lynx_collectionsRtListPopBackInt(std::int64_t id){ auto it=g_lists.find(id); if(it==g_lists.end()||it->second.empty()) return 0; auto v=it->second.back().v; it->second.pop_back(); return v.i; }
const char* lynx_collectionsRtListPopFrontStr(std::int64_t id){ auto it=g_lists.find(id); if(it==g_lists.end()||it->second.empty()) return stable_c(""); auto v=it->second.front().v; it->second.pop_front(); return stable(v.s); }
const char* lynx_collectionsRtListPopBackStr(std::int64_t id){ auto it=g_lists.find(id); if(it==g_lists.end()||it->second.empty()) return stable_c(""); auto v=it->second.back().v; it->second.pop_back(); return stable(v.s); }
std::int64_t lynx_collectionsRtListPeekFrontInt(std::int64_t id){ auto it=g_lists.find(id); if(it==g_lists.end()||it->second.empty()) return 0; return it->second.front().v.i; }
std::int64_t lynx_collectionsRtListPeekBackInt(std::int64_t id){ auto it=g_lists.find(id); if(it==g_lists.end()||it->second.empty()) return 0; return it->second.back().v.i; }
std::int64_t lynx_collectionsRtListPeekFrontKind(std::int64_t id){ auto it=g_lists.find(id); if(it==g_lists.end()||it->second.empty()) return -1; return (std::int64_t)it->second.front().v.kind; }
std::int64_t lynx_collectionsRtListPeekBackKind(std::int64_t id){ auto it=g_lists.find(id); if(it==g_lists.end()||it->second.empty()) return -1; return (std::int64_t)it->second.back().v.kind; }
std::int64_t lynx_collectionsRtListClear(std::int64_t id){ auto it=g_lists.find(id); if(it==g_lists.end()) return 0; it->second.clear(); return 1; }
std::int64_t lynx_collectionsRtListGetInt(std::int64_t id, std::int64_t index){ auto it=g_lists.find(id); if(it==g_lists.end()) return 0; if(index<0||(size_t)index>=it->second.size()) return 0; auto lit=it->second.begin(); std::advance(lit,(size_t)index); return lit->v.i; }
std::int64_t lynx_collectionsRtListGetKind(std::int64_t id, std::int64_t index){ auto it=g_lists.find(id); if(it==g_lists.end()) return -1; if(index<0||(size_t)index>=it->second.size()) return -1; auto lit=it->second.begin(); std::advance(lit,(size_t)index); return (std::int64_t)lit->v.kind; }
const char* lynx_collectionsRtListGetStr(std::int64_t id, std::int64_t index){ auto it=g_lists.find(id); if(it==g_lists.end()) return stable_c(""); if(index<0||(size_t)index>=it->second.size()) return stable_c(""); auto lit=it->second.begin(); std::advance(lit,(size_t)index); return stable(lit->v.s); }

int lynxer_module_init_v1(RegisterFunction reg, RegisterConstant, RegisterType) {
    int ok = 1;
    ok &= reg("mapNew", "lynx_collectionsRtMapNew", "cdecl:int64()");
    ok &= reg("mapFree", "lynx_collectionsRtMapFree", "cdecl:int64(int64)");
    ok &= reg("mapSize", "lynx_collectionsRtMapSize", "cdecl:int64(int64)");
    ok &= reg("mapHas", "lynx_collectionsRtMapHas", "cdecl:int64(int64,cstring)");
    ok &= reg("mapDelete", "lynx_collectionsRtMapDelete", "cdecl:int64(int64,cstring)");
    ok &= reg("mapClear", "lynx_collectionsRtMapClear", "cdecl:int64(int64)");
    ok &= reg("mapSetInt", "lynx_collectionsRtMapSetInt", "cdecl:int64(int64,cstring,int64)");
    ok &= reg("mapSetStr", "lynx_collectionsRtMapSetStr", "cdecl:int64(int64,cstring,cstring)");
    ok &= reg("mapSetFloat", "lynx_collectionsRtMapSetFloat", "cdecl:int64(int64,cstring,float64)");
    ok &= reg("mapSetBool", "lynx_collectionsRtMapSetBool", "cdecl:int64(int64,cstring,int64)");
    ok &= reg("mapGetKind", "lynx_collectionsRtMapGetKind", "cdecl:int64(int64,cstring)");
    ok &= reg("mapGetInt", "lynx_collectionsRtMapGetInt", "cdecl:int64(int64,cstring)");
    ok &= reg("mapGetStr", "lynx_collectionsRtMapGetStr", "cdecl:cstring(int64,cstring)");
    ok &= reg("mapGetFloat", "lynx_collectionsRtMapGetFloat", "cdecl:float64(int64,cstring)");
    ok &= reg("mapKeys", "lynx_collectionsRtMapKeys", "cdecl:cstring(int64)");
    ok &= reg("mapKeyAt", "lynx_collectionsRtMapKeyAt", "cdecl:cstring(int64,int64)");
    ok &= reg("mapSetIntKeyInt", "lynx_collectionsRtMapSetIntKeyInt", "cdecl:int64(int64,int64,int64)");
    ok &= reg("mapSetIntKeyStr", "lynx_collectionsRtMapSetIntKeyStr", "cdecl:int64(int64,int64,cstring)");
    ok &= reg("mapSetIntKeyFloat", "lynx_collectionsRtMapSetIntKeyFloat", "cdecl:int64(int64,int64,float64)");
    ok &= reg("mapSetIntKeyBool", "lynx_collectionsRtMapSetIntKeyBool", "cdecl:int64(int64,int64,int64)");
    ok &= reg("mapGetIntKeyInt", "lynx_collectionsRtMapGetIntKeyInt", "cdecl:int64(int64,int64)");
    ok &= reg("mapGetIntKeyStr", "lynx_collectionsRtMapGetIntKeyStr", "cdecl:cstring(int64,int64)");
    ok &= reg("mapGetIntKeyFloat", "lynx_collectionsRtMapGetIntKeyFloat", "cdecl:float64(int64,int64)");
    ok &= reg("mapHasIntKey", "lynx_collectionsRtMapHasIntKey", "cdecl:int64(int64,int64)");
    ok &= reg("mapDeleteIntKey", "lynx_collectionsRtMapDeleteIntKey", "cdecl:int64(int64,int64)");

    ok &= reg("setNew", "lynx_collectionsRtSetNew", "cdecl:int64()");
    ok &= reg("setFree", "lynx_collectionsRtSetFree", "cdecl:int64(int64)");
    ok &= reg("setSize", "lynx_collectionsRtSetSize", "cdecl:int64(int64)");
    ok &= reg("setAdd", "lynx_collectionsRtSetAdd", "cdecl:int64(int64,cstring)");
    ok &= reg("setHas", "lynx_collectionsRtSetHas", "cdecl:int64(int64,cstring)");
    ok &= reg("setDelete", "lynx_collectionsRtSetDelete", "cdecl:int64(int64,cstring)");
    ok &= reg("setClear", "lynx_collectionsRtSetClear", "cdecl:int64(int64)");
    ok &= reg("setValues", "lynx_collectionsRtSetValues", "cdecl:cstring(int64)");
    ok &= reg("setAddInt", "lynx_collectionsRtSetAddInt", "cdecl:int64(int64,int64)");
    ok &= reg("setHasInt", "lynx_collectionsRtSetHasInt", "cdecl:int64(int64,int64)");
    ok &= reg("setDeleteInt", "lynx_collectionsRtSetDeleteInt", "cdecl:int64(int64,int64)");

    ok &= reg("dequeNew", "lynx_collectionsRtDequeNew", "cdecl:int64()");
    ok &= reg("dequeFree", "lynx_collectionsRtDequeFree", "cdecl:int64(int64)");
    ok &= reg("dequeSize", "lynx_collectionsRtDequeSize", "cdecl:int64(int64)");
    ok &= reg("dequePushBackInt", "lynx_collectionsRtDequePushBackInt", "cdecl:int64(int64,int64)");
    ok &= reg("dequePushFrontInt", "lynx_collectionsRtDequePushFrontInt", "cdecl:int64(int64,int64)");
    ok &= reg("dequePushBackStr", "lynx_collectionsRtDequePushBackStr", "cdecl:int64(int64,cstring)");
    ok &= reg("dequePushFrontStr", "lynx_collectionsRtDequePushFrontStr", "cdecl:int64(int64,cstring)");
    ok &= reg("dequePopFrontInt", "lynx_collectionsRtDequePopFrontInt", "cdecl:int64(int64)");
    ok &= reg("dequePopBackInt", "lynx_collectionsRtDequePopBackInt", "cdecl:int64(int64)");
    ok &= reg("dequePopFrontStr", "lynx_collectionsRtDequePopFrontStr", "cdecl:cstring(int64)");
    ok &= reg("dequePopBackStr", "lynx_collectionsRtDequePopBackStr", "cdecl:cstring(int64)");
    ok &= reg("dequePeekFrontInt", "lynx_collectionsRtDequePeekFrontInt", "cdecl:int64(int64)");
    ok &= reg("dequePeekBackInt", "lynx_collectionsRtDequePeekBackInt", "cdecl:int64(int64)");
    ok &= reg("dequePeekFrontStr", "lynx_collectionsRtDequePeekFrontStr", "cdecl:cstring(int64)");
    ok &= reg("dequePeekBackStr", "lynx_collectionsRtDequePeekBackStr", "cdecl:cstring(int64)");
    ok &= reg("dequePeekFrontKind", "lynx_collectionsRtDequePeekFrontKind", "cdecl:int64(int64)");
    ok &= reg("dequePeekBackKind", "lynx_collectionsRtDequePeekBackKind", "cdecl:int64(int64)");
    ok &= reg("dequeClear", "lynx_collectionsRtDequeClear", "cdecl:int64(int64)");

    ok &= reg("heapNew", "lynx_collectionsRtHeapNew", "cdecl:int64()");
    ok &= reg("heapFree", "lynx_collectionsRtHeapFree", "cdecl:int64(int64)");
    ok &= reg("heapSize", "lynx_collectionsRtHeapSize", "cdecl:int64(int64)");
    ok &= reg("heapPush", "lynx_collectionsRtHeapPush", "cdecl:int64(int64,int64)");
    ok &= reg("heapPop", "lynx_collectionsRtHeapPop", "cdecl:int64(int64)");
    ok &= reg("heapPeek", "lynx_collectionsRtHeapPeek", "cdecl:int64(int64)");
    ok &= reg("heapClear", "lynx_collectionsRtHeapClear", "cdecl:int64(int64)");

    ok &= reg("listNew", "lynx_collectionsRtListNew", "cdecl:int64()");
    ok &= reg("listFree", "lynx_collectionsRtListFree", "cdecl:int64(int64)");
    ok &= reg("listSize", "lynx_collectionsRtListSize", "cdecl:int64(int64)");
    ok &= reg("listPushBackInt", "lynx_collectionsRtListPushBackInt", "cdecl:int64(int64,int64)");
    ok &= reg("listPushFrontInt", "lynx_collectionsRtListPushFrontInt", "cdecl:int64(int64,int64)");
    ok &= reg("listPushBackStr", "lynx_collectionsRtListPushBackStr", "cdecl:int64(int64,cstring)");
    ok &= reg("listPushFrontStr", "lynx_collectionsRtListPushFrontStr", "cdecl:int64(int64,cstring)");
    ok &= reg("listPopFrontInt", "lynx_collectionsRtListPopFrontInt", "cdecl:int64(int64)");
    ok &= reg("listPopBackInt", "lynx_collectionsRtListPopBackInt", "cdecl:int64(int64)");
    ok &= reg("listPopFrontStr", "lynx_collectionsRtListPopFrontStr", "cdecl:cstring(int64)");
    ok &= reg("listPopBackStr", "lynx_collectionsRtListPopBackStr", "cdecl:cstring(int64)");
    ok &= reg("listPeekFrontInt", "lynx_collectionsRtListPeekFrontInt", "cdecl:int64(int64)");
    ok &= reg("listPeekBackInt", "lynx_collectionsRtListPeekBackInt", "cdecl:int64(int64)");
    ok &= reg("listPeekFrontKind", "lynx_collectionsRtListPeekFrontKind", "cdecl:int64(int64)");
    ok &= reg("listPeekBackKind", "lynx_collectionsRtListPeekBackKind", "cdecl:int64(int64)");
    ok &= reg("listClear", "lynx_collectionsRtListClear", "cdecl:int64(int64)");
    ok &= reg("listGetInt", "lynx_collectionsRtListGetInt", "cdecl:int64(int64,int64)");
    ok &= reg("listGetKind", "lynx_collectionsRtListGetKind", "cdecl:int64(int64,int64)");
    ok &= reg("listGetStr", "lynx_collectionsRtListGetStr", "cdecl:cstring(int64,int64)");

    return ok ? 0 : 1;
}

} // extern "C"
