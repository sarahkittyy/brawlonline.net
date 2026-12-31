#pragma once
// The part of picojson's interface her rule files use, for the differential tests.
#include <map>
#include <string>
#include <variant>
#include <vector>
namespace picojson {
struct null {}; class value; using array=std::vector<value>; using object=std::map<std::string,value>;
class value { std::variant<null,bool,double,std::string,std::vector<value>,std::map<std::string,value>> v;
public: value() {} explicit value(bool b):v(b) {} explicit value(double d):v(d) {} explicit value(const std::string& s):v(s) {} explicit value(const char* s):v(std::string(s)) {} explicit value(const array& a):v(a) {} explicit value(const object& o):v(o) {}
 template<class T> bool is() const { return std::holds_alternative<T>(v); } template<class T> const T& get() const { return std::get<T>(v); } template<class T> T& get() { return std::get<T>(v); } std::string serialize(bool=false) const { return ""; } };
}
