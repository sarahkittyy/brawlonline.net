#pragma once
// Enough of {fmt} for the desktop's pure rule files in the differential tests: the texts are not compared.
#include <string>
namespace fmt { template<class... A> std::string format(A&&...) { return "x"; } template<class... A> int join(A&&...) { return 0; } template<class T> std::string to_string(T) { return "x"; } }
