//! A compact model of the C and C++ standard libraries, written as
//! simplified declarations and parsed by the same parser. It gives
//! completion, hover and member types for `<vector>`, `<cstdio>` and the
//! rest without any system headers.

const STDDEF: &str = r#"
typedef unsigned long long size_t;
typedef long long ptrdiff_t;
typedef long long intptr_t;
typedef unsigned long long uintptr_t;
typedef long double max_align_t;
#define NULL 0
#define offsetof(type, member) ((size_t)&((type*)0)->member)
namespace std { typedef decltype(nullptr) nullptr_t; using ::size_t; using ::ptrdiff_t; enum class byte : unsigned char {}; }
"#;

const STDINT: &str = r#"
typedef signed char int8_t;
typedef short int16_t;
typedef int int32_t;
typedef long long int64_t;
typedef unsigned char uint8_t;
typedef unsigned short uint16_t;
typedef unsigned int uint32_t;
typedef unsigned long long uint64_t;
typedef long long intmax_t;
typedef unsigned long long uintmax_t;
typedef signed char int_least8_t; typedef short int_least16_t; typedef int int_least32_t; typedef long long int_least64_t;
typedef unsigned char uint_least8_t; typedef unsigned short uint_least16_t; typedef unsigned int uint_least32_t; typedef unsigned long long uint_least64_t;
typedef signed char int_fast8_t; typedef int int_fast16_t; typedef int int_fast32_t; typedef long long int_fast64_t;
typedef unsigned char uint_fast8_t; typedef unsigned int uint_fast16_t; typedef unsigned int uint_fast32_t; typedef unsigned long long uint_fast64_t;
#define INT8_MIN (-128)
#define INT8_MAX 127
#define INT16_MIN (-32768)
#define INT16_MAX 32767
#define INT32_MIN (-2147483647 - 1)
#define INT32_MAX 2147483647
#define INT64_MIN (-9223372036854775807LL - 1)
#define INT64_MAX 9223372036854775807LL
#define UINT8_MAX 255
#define UINT16_MAX 65535
#define UINT32_MAX 0xffffffffU
#define UINT64_MAX 0xffffffffffffffffULL
#define SIZE_MAX UINT64_MAX
#define INTPTR_MAX INT64_MAX
#define UINTPTR_MAX UINT64_MAX
#define INT8_C(x) (x)
#define INT16_C(x) (x)
#define INT32_C(x) (x)
#define INT64_C(x) (x ## LL)
#define UINT8_C(x) (x)
#define UINT16_C(x) (x)
#define UINT32_C(x) (x ## U)
#define UINT64_C(x) (x ## ULL)
"#;

const LIMITS_H: &str = r#"
#define CHAR_BIT 8
#define SCHAR_MIN (-128)
#define SCHAR_MAX 127
#define UCHAR_MAX 255
#define CHAR_MIN SCHAR_MIN
#define CHAR_MAX SCHAR_MAX
#define SHRT_MIN (-32768)
#define SHRT_MAX 32767
#define USHRT_MAX 65535
#define INT_MIN (-2147483647 - 1)
#define INT_MAX 2147483647
#define UINT_MAX 0xffffffffU
#define LONG_MIN (-2147483647L - 1)
#define LONG_MAX 2147483647L
#define ULONG_MAX 0xffffffffUL
#define LLONG_MIN (-9223372036854775807LL - 1)
#define LLONG_MAX 9223372036854775807LL
#define ULLONG_MAX 0xffffffffffffffffULL
"#;

const FLOAT_H: &str = r#"
#define FLT_EPSILON 1.192092896e-07F
#define FLT_MAX 3.402823466e+38F
#define FLT_MIN 1.175494351e-38F
#define DBL_EPSILON 2.2204460492503131e-016
#define DBL_MAX 1.7976931348623158e+308
#define DBL_MIN 2.2250738585072014e-308
#define FLT_DIG 6
#define DBL_DIG 15
"#;

const STDBOOL: &str = r#"
#define bool _Bool
#define true 1
#define false 0
"#;

const STDARG: &str = r#"
typedef char* va_list;
#define va_start(ap, last) ((void)0)
#define va_arg(ap, type) (*(type*)ap)
#define va_end(ap) ((void)0)
#define va_copy(dest, src) ((void)0)
"#;

const ASSERT_H: &str = r#"
/// Abort the program when the expression is false (unless NDEBUG is defined).
#define assert(expression) ((void)0)
#define static_assert _Static_assert
"#;

const ERRNO_H: &str = r#"
extern int errno;
#define EDOM 33
#define ERANGE 34
#define EINVAL 22
#define ENOENT 2
#define ENOMEM 12
#define EACCES 13
#define EEXIST 17
#define EAGAIN 11
#define EINTR 4
#define EBADF 9
"#;

const STDIO: &str = r#"
#include <stddef.h>
#include <stdarg.h>
/// An open stream.
typedef struct _iobuf { void* _Placeholder; } FILE;
typedef long long fpos_t;
#define EOF (-1)
#define BUFSIZ 512
#define FILENAME_MAX 260
#define SEEK_SET 0
#define SEEK_CUR 1
#define SEEK_END 2
#define _IOFBF 0
#define _IOLBF 64
#define _IONBF 4
/// Standard input stream.
extern FILE* stdin;
/// Standard output stream.
extern FILE* stdout;
/// Standard error stream.
extern FILE* stderr;
/// Print formatted output to stdout. Returns the number of characters written.
int printf(const char* format, ...);
/// Print formatted output to a stream.
int fprintf(FILE* stream, const char* format, ...);
/// Print formatted output into a buffer. Prefer snprintf.
int sprintf(char* buffer, const char* format, ...);
/// Print at most `size - 1` characters into a buffer and terminate it.
int snprintf(char* buffer, size_t size, const char* format, ...);
int vprintf(const char* format, va_list args);
int vfprintf(FILE* stream, const char* format, va_list args);
int vsprintf(char* buffer, const char* format, va_list args);
int vsnprintf(char* buffer, size_t size, const char* format, va_list args);
/// Read formatted input from stdin.
int scanf(const char* format, ...);
int fscanf(FILE* stream, const char* format, ...);
int sscanf(const char* buffer, const char* format, ...);
int vscanf(const char* format, va_list args);
int vsscanf(const char* buffer, const char* format, va_list args);
/// Open a file. Mode is "r", "w", "a", optionally with "+" and "b".
FILE* fopen(const char* filename, const char* mode);
FILE* freopen(const char* filename, const char* mode, FILE* stream);
/// Close a stream. Returns 0 on success.
int fclose(FILE* stream);
int fflush(FILE* stream);
/// Read up to `count` objects of `size` bytes.
size_t fread(void* buffer, size_t size, size_t count, FILE* stream);
/// Write `count` objects of `size` bytes.
size_t fwrite(const void* buffer, size_t size, size_t count, FILE* stream);
int fgetc(FILE* stream);
int getc(FILE* stream);
int getchar(void);
/// Read a line of at most `count - 1` characters, keeping the newline.
char* fgets(char* str, int count, FILE* stream);
int fputc(int ch, FILE* stream);
int putc(int ch, FILE* stream);
int putchar(int ch);
int fputs(const char* str, FILE* stream);
/// Write a string and a newline to stdout.
int puts(const char* str);
int ungetc(int ch, FILE* stream);
int fseek(FILE* stream, long offset, int origin);
long ftell(FILE* stream);
void rewind(FILE* stream);
int fgetpos(FILE* stream, fpos_t* pos);
int fsetpos(FILE* stream, const fpos_t* pos);
int feof(FILE* stream);
int ferror(FILE* stream);
void clearerr(FILE* stream);
/// Print a message and the description of errno to stderr.
void perror(const char* s);
int remove(const char* filename);
int rename(const char* old_filename, const char* new_filename);
FILE* tmpfile(void);
char* tmpnam(char* filename);
void setbuf(FILE* stream, char* buffer);
int setvbuf(FILE* stream, char* buffer, int mode, size_t size);
"#;

const STDLIB: &str = r#"
#include <stddef.h>
#define EXIT_SUCCESS 0
#define EXIT_FAILURE 1
#define RAND_MAX 0x7fff
typedef struct { int quot; int rem; } div_t;
typedef struct { long quot; long rem; } ldiv_t;
typedef struct { long long quot; long long rem; } lldiv_t;
/// Allocate `size` bytes of uninitialized memory. Free with free().
void* malloc(size_t size);
/// Allocate zeroed memory for `num` objects of `size` bytes.
void* calloc(size_t num, size_t size);
/// Resize a block from malloc, calloc or realloc.
void* realloc(void* ptr, size_t new_size);
/// Release memory from malloc, calloc or realloc.
void free(void* ptr);
void* aligned_alloc(size_t alignment, size_t size);
/// Terminate the program, flushing streams and running atexit handlers.
void exit(int exit_code);
void quick_exit(int exit_code);
void _Exit(int exit_code);
/// Terminate abnormally without cleanup.
void abort(void);
int atexit(void (*func)(void));
char* getenv(const char* name);
int system(const char* command);
/// Convert a string to int. Use strtol for error checking.
int atoi(const char* str);
long atol(const char* str);
long long atoll(const char* str);
double atof(const char* str);
long strtol(const char* str, char** str_end, int base);
long long strtoll(const char* str, char** str_end, int base);
unsigned long strtoul(const char* str, char** str_end, int base);
unsigned long long strtoull(const char* str, char** str_end, int base);
double strtod(const char* str, char** str_end);
float strtof(const char* str, char** str_end);
long double strtold(const char* str, char** str_end);
/// Pseudo-random integer in [0, RAND_MAX].
int rand(void);
void srand(unsigned seed);
/// Sort an array with a comparison function returning <0, 0 or >0.
void qsort(void* ptr, size_t count, size_t size, int (*comp)(const void*, const void*));
void* bsearch(const void* key, const void* ptr, size_t count, size_t size, int (*comp)(const void*, const void*));
int abs(int n);
long labs(long n);
long long llabs(long long n);
div_t div(int x, int y);
ldiv_t ldiv(long x, long y);
lldiv_t lldiv(long long x, long long y);
"#;

const STRING_H: &str = r#"
#include <stddef.h>
/// Length of a null-terminated string.
size_t strlen(const char* str);
/// Copy a null-terminated string. The destination must be large enough.
char* strcpy(char* dest, const char* src);
char* strncpy(char* dest, const char* src, size_t count);
char* strcat(char* dest, const char* src);
char* strncat(char* dest, const char* src, size_t count);
/// Compare two strings: <0, 0 or >0.
int strcmp(const char* lhs, const char* rhs);
int strncmp(const char* lhs, const char* rhs, size_t count);
int strcoll(const char* lhs, const char* rhs);
char* strchr(const char* str, int ch);
char* strrchr(const char* str, int ch);
char* strstr(const char* str, const char* substr);
char* strpbrk(const char* dest, const char* breakset);
size_t strspn(const char* dest, const char* src);
size_t strcspn(const char* dest, const char* src);
char* strtok(char* str, const char* delim);
char* strdup(const char* str);
char* strerror(int errnum);
/// Copy `count` bytes. The regions must not overlap.
void* memcpy(void* dest, const void* src, size_t count);
/// Copy `count` bytes; the regions may overlap.
void* memmove(void* dest, const void* src, size_t count);
/// Fill `count` bytes with a value.
void* memset(void* dest, int ch, size_t count);
int memcmp(const void* lhs, const void* rhs, size_t count);
void* memchr(const void* ptr, int ch, size_t count);
"#;

const CTYPE: &str = r#"
int isalnum(int ch); int isalpha(int ch); int islower(int ch); int isupper(int ch);
int isdigit(int ch); int isxdigit(int ch); int iscntrl(int ch); int isgraph(int ch);
int isspace(int ch); int isblank(int ch); int isprint(int ch); int ispunct(int ch);
int tolower(int ch); int toupper(int ch);
"#;

const MATH: &str = r#"
#define M_PI 3.14159265358979323846
#define M_E 2.71828182845904523536
#define M_SQRT2 1.41421356237309504880
#define HUGE_VAL __builtin_huge_val()
#define INFINITY __builtin_inff()
#define NAN __builtin_nanf("")
double fabs(double x); float fabsf(float x);
double fmod(double x, double y);
double remainder(double x, double y);
double fmax(double x, double y); double fmin(double x, double y);
double exp(double x); double exp2(double x); double expm1(double x);
double log(double x); double log10(double x); double log2(double x); double log1p(double x);
/// x raised to the power y.
double pow(double x, double y); float powf(float x, float y);
/// Square root.
double sqrt(double x); float sqrtf(float x);
double cbrt(double x);
double hypot(double x, double y);
double sin(double x); double cos(double x); double tan(double x);
float sinf(float x); float cosf(float x); float tanf(float x);
double asin(double x); double acos(double x); double atan(double x);
/// Arc tangent of y/x using the signs of both to find the quadrant.
double atan2(double y, double x); float atan2f(float y, float x);
double sinh(double x); double cosh(double x); double tanh(double x);
double ceil(double x); double floor(double x); double trunc(double x);
float ceilf(float x); float floorf(float x);
double round(double x); long lround(double x); float roundf(float x);
double nearbyint(double x); double rint(double x);
double frexp(double x, int* exp); double ldexp(double x, int exp);
double modf(double x, double* iptr);
double copysign(double x, double y);
int isnan(double x); int isinf(double x); int isfinite(double x); int signbit(double x);
"#;

const TIME_H: &str = r#"
#include <stddef.h>
typedef long long time_t;
typedef long clock_t;
#define CLOCKS_PER_SEC 1000
struct tm { int tm_sec; int tm_min; int tm_hour; int tm_mday; int tm_mon; int tm_year; int tm_wday; int tm_yday; int tm_isdst; };
struct timespec { time_t tv_sec; long tv_nsec; };
/// Current calendar time, also stored through `arg` when not null.
time_t time(time_t* arg);
/// Processor time used, in CLOCKS_PER_SEC units.
clock_t clock(void);
double difftime(time_t time_end, time_t time_beg);
time_t mktime(struct tm* time);
struct tm* localtime(const time_t* time);
struct tm* gmtime(const time_t* time);
char* asctime(const struct tm* time_ptr);
char* ctime(const time_t* time);
size_t strftime(char* str, size_t count, const char* format, const struct tm* tp);
"#;

const SIGNAL: &str = r#"
typedef int sig_atomic_t;
#define SIGINT 2
#define SIGILL 4
#define SIGFPE 8
#define SIGSEGV 11
#define SIGTERM 15
#define SIGABRT 22
void (*signal(int sig, void (*handler)(int)))(int);
int raise(int sig);
"#;

const SETJMP: &str = r#"
typedef int jmp_buf[16];
int setjmp(jmp_buf env);
void longjmp(jmp_buf env, int status);
"#;

const WCHAR: &str = r#"
#include <stddef.h>
size_t wcslen(const wchar_t* str);
wchar_t* wcscpy(wchar_t* dest, const wchar_t* src);
int wcscmp(const wchar_t* lhs, const wchar_t* rhs);
int wprintf(const wchar_t* format, ...);
int swprintf(wchar_t* buffer, size_t size, const wchar_t* format, ...);
"#;

// ── C++ ────────────────────────────────────────────────────────────────

const CPP_CORE: &str = r#"
#include <stddef.h>
namespace std {
/// A lightweight view of a braced list of values.
template <class T> class initializer_list {
public:
    using value_type = T;
    using iterator = const T*;
    using const_iterator = const T*;
    size_t size() const noexcept;
    const T* begin() const noexcept;
    const T* end() const noexcept;
};
template <class T> class allocator {
public:
    using value_type = T;
    T* allocate(size_t n);
    void deallocate(T* p, size_t n);
};
template <class T> struct less { bool operator()(const T& a, const T& b) const; };
template <class T> struct greater { bool operator()(const T& a, const T& b) const; };
template <class T> struct equal_to { bool operator()(const T& a, const T& b) const; };
template <class T> struct hash { size_t operator()(const T& value) const; };
template <class T> struct plus { T operator()(const T& a, const T& b) const; };
template <class T> struct minus { T operator()(const T& a, const T& b) const; };
template <class T> struct multiplies { T operator()(const T& a, const T& b) const; };
/// Iterator category tags.
struct input_iterator_tag {}; struct output_iterator_tag {}; struct forward_iterator_tag {};
struct bidirectional_iterator_tag {}; struct random_access_iterator_tag {};
template <class It> struct iterator_traits { using value_type = typename It::value_type; using difference_type = ptrdiff_t; };
}
"#;

const UTILITY: &str = r#"
#include <__core>
namespace std {
/// A pair of values with members `first` and `second`.
template <class T1, class T2> struct pair {
    using first_type = T1;
    using second_type = T2;
    /// The first value.
    T1 first;
    /// The second value.
    T2 second;
    pair();
    pair(const T1& x, const T2& y);
    void swap(pair& other) noexcept;
};
/// Make a pair, deducing the types from the arguments.
template <class T1, class T2> pair<T1, T2> make_pair(T1 x, T2 y);
/// Cast to an rvalue reference so the value can be moved from.
template <class T> T&& move(T& t) noexcept;
/// Forward an argument preserving its value category.
template <class T> T&& forward(T& t) noexcept;
/// Swap two values.
template <class T> void swap(T& a, T& b) noexcept;
/// Replace a value and return the old one.
template <class T, class U = T> T exchange(T& obj, U&& new_value);
template <class T> const T& as_const(T& t) noexcept;
template <class T> T declval() noexcept;
struct in_place_t {};
struct piecewise_construct_t {};
template <class T, T... Ints> struct integer_sequence {};
template <size_t... Ints> using index_sequence = integer_sequence<size_t, Ints...>;
}
"#;

const TUPLE: &str = r#"
#include <utility>
namespace std {
/// A fixed-size collection of values of different types.
template <class... Types> class tuple {
public:
    tuple();
    tuple(const Types&... args);
    void swap(tuple& other);
};
template <class... Types> tuple<Types...> make_tuple(Types&&... args);
template <class... Types> tuple<Types&...> tie(Types&... args) noexcept;
template <class... Types> tuple<Types&&...> forward_as_tuple(Types&&... args) noexcept;
template <size_t I, class T> auto& get(T& t) noexcept;
template <class T> struct tuple_size;
template <size_t I, class T> struct tuple_element;
template <class F, class Tuple> auto apply(F&& f, Tuple&& t);
}
"#;

const STRING: &str = r#"
#include <__core>
#include <string_view>
#include <iosfwd>
namespace std {
/// A contiguous, growable sequence of $C.
class $S {
public:
    using value_type = $C;
    using size_type = size_t;
    using reference = $C&;
    using const_reference = const $C&;
    using pointer = $C*;
    using iterator = $C*;
    using const_iterator = const $C*;
    using reverse_iterator = $C*;
    /// The largest size_type value; "not found" for find().
    static const size_type npos = -1;
    $S();
    $S(const $C* s);
    $S(const $C* s, size_type count);
    $S(size_type count, $C ch);
    $S(const $S& other);
    $S(const $S& other, size_type pos, size_type count = npos);
    $S(initializer_list<$C> list);
    template <class It> $S(It first, It last);
    $S& operator=(const $S& other);
    $S& operator=(const $C* s);
    $S& assign(const $S& str);
    $S& assign(size_type count, $C ch);
    /// Character at `pos`, with bounds checking.
    reference at(size_type pos);
    const_reference at(size_type pos) const;
    reference operator[](size_type pos);
    const_reference operator[](size_type pos) const;
    reference front();
    reference back();
    /// Null-terminated contents.
    const $C* c_str() const noexcept;
    const $C* data() const noexcept;
    iterator begin() noexcept;
    const_iterator begin() const noexcept;
    iterator end() noexcept;
    const_iterator end() const noexcept;
    const_iterator cbegin() const noexcept;
    const_iterator cend() const noexcept;
    reverse_iterator rbegin() noexcept;
    reverse_iterator rend() noexcept;
    bool empty() const noexcept;
    /// Number of characters.
    size_type size() const noexcept;
    size_type length() const noexcept;
    size_type max_size() const noexcept;
    void reserve(size_type new_cap);
    size_type capacity() const noexcept;
    void shrink_to_fit();
    void clear() noexcept;
    $S& insert(size_type index, const $S& str);
    $S& insert(size_type index, const $C* s);
    $S& insert(size_type index, size_type count, $C ch);
    $S& erase(size_type index = 0, size_type count = npos);
    iterator erase(const_iterator position);
    void push_back($C ch);
    void pop_back();
    $S& append(const $S& str);
    $S& append(const $C* s);
    $S& append(size_type count, $C ch);
    $S& operator+=(const $S& str);
    $S& operator+=($C ch);
    $S& operator+=(const $C* s);
    int compare(const $S& str) const noexcept;
    bool starts_with(const $C* s) const noexcept;
    bool ends_with(const $C* s) const noexcept;
    bool contains(const $C* s) const noexcept;
    $S& replace(size_type pos, size_type count, const $S& str);
    /// The substring [pos, pos + count).
    $S substr(size_type pos = 0, size_type count = npos) const;
    size_type copy($C* dest, size_type count, size_type pos = 0) const;
    void resize(size_type count);
    void resize(size_type count, $C ch);
    void swap($S& other) noexcept;
    /// Position of the first occurrence, or npos.
    size_type find(const $S& str, size_type pos = 0) const noexcept;
    size_type find(const $C* s, size_type pos = 0) const;
    size_type find($C ch, size_type pos = 0) const noexcept;
    size_type rfind(const $S& str, size_type pos = npos) const noexcept;
    size_type rfind($C ch, size_type pos = npos) const noexcept;
    size_type find_first_of(const $S& str, size_type pos = 0) const noexcept;
    size_type find_first_not_of(const $S& str, size_type pos = 0) const noexcept;
    size_type find_last_of(const $S& str, size_type pos = npos) const noexcept;
    size_type find_last_not_of(const $S& str, size_type pos = npos) const noexcept;
};
$S operator+(const $S& lhs, const $S& rhs);
bool operator==(const $S& lhs, const $S& rhs);
"#;

const STRING_TAIL: &str = r#"
/// Convert a string to int.
int stoi(const string& str, size_t* pos = nullptr, int base = 10);
long stol(const string& str, size_t* pos = nullptr, int base = 10);
long long stoll(const string& str, size_t* pos = nullptr, int base = 10);
unsigned long stoul(const string& str, size_t* pos = nullptr, int base = 10);
unsigned long long stoull(const string& str, size_t* pos = nullptr, int base = 10);
float stof(const string& str, size_t* pos = nullptr);
double stod(const string& str, size_t* pos = nullptr);
/// Convert a number to its decimal string.
string to_string(int value);
string to_string(long value);
string to_string(long long value);
string to_string(unsigned value);
string to_string(unsigned long long value);
string to_string(double value);
wstring to_wstring(int value);
/// Read a line from a stream into `str`, without the delimiter.
istream& getline(istream& input, string& str);
istream& getline(istream& input, string& str, char delim);
using u8string = string;
using u16string = wstring;
using u32string = wstring;
inline namespace literals { string operator""s(const char* str, size_t len); }
}
"#;

const STRING_VIEW: &str = r#"
#include <__core>
namespace std {
/// A non-owning view of a character sequence.
class string_view {
public:
    using value_type = char;
    using size_type = size_t;
    using iterator = const char*;
    using const_iterator = const char*;
    static const size_type npos = -1;
    string_view() noexcept;
    string_view(const char* s);
    string_view(const char* s, size_type count);
    const char& operator[](size_type pos) const;
    const char& at(size_type pos) const;
    const char& front() const;
    const char& back() const;
    const char* data() const noexcept;
    const_iterator begin() const noexcept;
    const_iterator end() const noexcept;
    size_type size() const noexcept;
    size_type length() const noexcept;
    bool empty() const noexcept;
    void remove_prefix(size_type n);
    void remove_suffix(size_type n);
    string_view substr(size_type pos = 0, size_type count = npos) const;
    int compare(string_view v) const noexcept;
    bool starts_with(string_view sv) const noexcept;
    bool ends_with(string_view sv) const noexcept;
    bool contains(string_view sv) const noexcept;
    size_type find(string_view v, size_type pos = 0) const noexcept;
    size_type rfind(string_view v, size_type pos = npos) const noexcept;
    size_type find_first_of(string_view v, size_type pos = 0) const noexcept;
    size_type find_last_of(string_view v, size_type pos = npos) const noexcept;
};
using wstring_view = string_view;
}
"#;

/// Sequence containers share most of their interface.
const SEQUENCE: &str = r#"
    using value_type = T;
    using allocator_type = Allocator;
    using size_type = size_t;
    using difference_type = ptrdiff_t;
    using reference = T&;
    using const_reference = const T&;
    using pointer = T*;
    using const_pointer = const T*;
    using iterator = T*;
    using const_iterator = const T*;
    using reverse_iterator = T*;
    using const_reverse_iterator = const T*;
    $S();
    explicit $S(size_type count);
    $S(size_type count, const T& value);
    $S(initializer_list<T> init);
    template <class It> $S(It first, It last);
    $S(const $S& other);
    $S& operator=(const $S& other);
    void assign(size_type count, const T& value);
    reference front();
    const_reference front() const;
    reference back();
    const_reference back() const;
    iterator begin() noexcept;
    const_iterator begin() const noexcept;
    iterator end() noexcept;
    const_iterator end() const noexcept;
    const_iterator cbegin() const noexcept;
    const_iterator cend() const noexcept;
    reverse_iterator rbegin() noexcept;
    reverse_iterator rend() noexcept;
    /// True when the container has no elements.
    bool empty() const noexcept;
    /// Number of elements.
    size_type size() const noexcept;
    size_type max_size() const noexcept;
    /// Remove all elements.
    void clear() noexcept;
    iterator insert(const_iterator pos, const T& value);
    iterator insert(const_iterator pos, size_type count, const T& value);
    template <class It> iterator insert(const_iterator pos, It first, It last);
    /// Construct an element in place before `pos`.
    template <class... Args> iterator emplace(const_iterator pos, Args&&... args);
    iterator erase(const_iterator pos);
    iterator erase(const_iterator first, const_iterator last);
    /// Append a copy of `value`.
    void push_back(const T& value);
    /// Construct an element in place at the end.
    template <class... Args> reference emplace_back(Args&&... args);
    /// Remove the last element.
    void pop_back();
    void resize(size_type count);
    void resize(size_type count, const T& value);
    void swap($S& other) noexcept;
"#;

const VECTOR: &str = r#"
#include <__core>
namespace std {
/// A dynamic contiguous array.
template <class T, class Allocator = allocator<T>> class vector {
public:
$SEQ
    /// Element at `pos`, with bounds checking.
    reference at(size_type pos);
    const_reference at(size_type pos) const;
    reference operator[](size_type pos);
    const_reference operator[](size_type pos) const;
    /// Pointer to the underlying array.
    T* data() noexcept;
    const T* data() const noexcept;
    /// Reserve storage for at least `new_cap` elements.
    void reserve(size_type new_cap);
    size_type capacity() const noexcept;
    void shrink_to_fit();
};
}
"#;

const DEQUE: &str = r#"
#include <__core>
namespace std {
/// A double-ended queue with fast insertion at both ends.
template <class T, class Allocator = allocator<T>> class deque {
public:
$SEQ
    reference at(size_type pos);
    reference operator[](size_type pos);
    const_reference operator[](size_type pos) const;
    void push_front(const T& value);
    template <class... Args> reference emplace_front(Args&&... args);
    void pop_front();
    void shrink_to_fit();
};
}
"#;

const LIST: &str = r#"
#include <__core>
namespace std {
/// A doubly-linked list.
template <class T, class Allocator = allocator<T>> class list {
public:
$SEQ
    void push_front(const T& value);
    template <class... Args> reference emplace_front(Args&&... args);
    void pop_front();
    void splice(const_iterator pos, list& other);
    void remove(const T& value);
    template <class Pred> void remove_if(Pred p);
    void reverse() noexcept;
    void unique();
    void sort();
    template <class Compare> void sort(Compare comp);
    void merge(list& other);
};
/// A singly-linked list.
template <class T, class Allocator = allocator<T>> class forward_list {
public:
    using value_type = T;
    using reference = T&;
    using iterator = T*;
    using const_iterator = const T*;
    forward_list();
    forward_list(initializer_list<T> init);
    reference front();
    iterator begin() noexcept;
    iterator end() noexcept;
    bool empty() const noexcept;
    void clear() noexcept;
    void push_front(const T& value);
    template <class... Args> reference emplace_front(Args&&... args);
    void pop_front();
    iterator insert_after(const_iterator pos, const T& value);
    iterator erase_after(const_iterator pos);
    void remove(const T& value);
    void reverse() noexcept;
    void sort();
};
}
"#;

const ARRAY: &str = r#"
#include <__core>
namespace std {
/// A fixed-size array with value semantics.
template <class T, size_t N> struct array {
    using value_type = T;
    using size_type = size_t;
    using reference = T&;
    using const_reference = const T&;
    using iterator = T*;
    using const_iterator = const T*;
    reference at(size_type pos);
    const_reference at(size_type pos) const;
    reference operator[](size_type pos);
    const_reference operator[](size_type pos) const;
    reference front();
    reference back();
    T* data() noexcept;
    iterator begin() noexcept;
    const_iterator begin() const noexcept;
    iterator end() noexcept;
    const_iterator end() const noexcept;
    bool empty() const noexcept;
    size_type size() const noexcept;
    /// Assign `value` to every element.
    void fill(const T& value);
    void swap(array& other) noexcept;
};
}
"#;

const SPAN: &str = r#"
#include <__core>
namespace std {
/// A non-owning view of a contiguous sequence.
template <class T, size_t Extent = -1> class span {
public:
    using element_type = T;
    using value_type = T;
    using size_type = size_t;
    using reference = T&;
    using iterator = T*;
    span() noexcept;
    template <class It> span(It first, size_type count);
    reference operator[](size_type idx) const;
    reference front() const;
    reference back() const;
    T* data() const noexcept;
    iterator begin() const noexcept;
    iterator end() const noexcept;
    size_type size() const noexcept;
    size_type size_bytes() const noexcept;
    bool empty() const noexcept;
    span first(size_type count) const;
    span last(size_type count) const;
    span subspan(size_type offset, size_type count = -1) const;
};
}
"#;

/// Associative containers.
const ASSOC: &str = r#"
    using size_type = size_t;
    using reference = value_type&;
    using const_reference = const value_type&;
    using iterator = value_type*;
    using const_iterator = const value_type*;
    $S();
    $S(initializer_list<value_type> init);
    template <class It> $S(It first, It last);
    $S(const $S& other);
    $S& operator=(const $S& other);
    iterator begin() noexcept;
    const_iterator begin() const noexcept;
    iterator end() noexcept;
    const_iterator end() const noexcept;
    const_iterator cbegin() const noexcept;
    const_iterator cend() const noexcept;
    bool empty() const noexcept;
    size_type size() const noexcept;
    void clear() noexcept;
    /// Insert a value if its key is not present. Returns the position and
    /// whether insertion happened.
    pair<iterator, bool> insert(const value_type& value);
    template <class... Args> pair<iterator, bool> emplace(Args&&... args);
    iterator erase(const_iterator pos);
    /// Remove the elements with this key. Returns the number removed.
    size_type erase(const key_type& key);
    void swap($S& other) noexcept;
    /// Number of elements with this key.
    size_type count(const key_type& key) const;
    /// Iterator to the element with this key, or end().
    iterator find(const key_type& key);
    const_iterator find(const key_type& key) const;
    /// True when an element with this key exists.
    bool contains(const key_type& key) const;
    pair<iterator, iterator> equal_range(const key_type& key);
"#;

const MAPPED: &str = r#"
    using key_type = Key;
    using mapped_type = T;
    using value_type = pair<const Key, T>;
"#;

const MAPPED_ACCESS: &str = r#"
    /// Value for `key`, inserting a default-constructed one when missing.
    T& operator[](const Key& key);
    /// Value for `key`, with bounds checking.
    T& at(const Key& key);
    const T& at(const Key& key) const;
    template <class... Args> pair<iterator, bool> try_emplace(const Key& k, Args&&... args);
    template <class M> pair<iterator, bool> insert_or_assign(const Key& k, M&& obj);
"#;

const SETTED: &str = r#"
    using key_type = Key;
    using value_type = Key;
"#;

const ORDERED: &str = r#"
    iterator lower_bound(const key_type& key);
    iterator upper_bound(const key_type& key);
"#;

const UNORDERED: &str = r#"
    size_type bucket_count() const;
    float load_factor() const;
    void rehash(size_type count);
    void reserve(size_type count);
"#;

const MEMORY: &str = r#"
#include <__core>
#include <utility>
namespace std {
/// Sole ownership of an object, deleted when the pointer goes out of scope.
template <class T, class Deleter = void> class unique_ptr {
public:
    using pointer = T*;
    using element_type = T;
    unique_ptr() noexcept;
    explicit unique_ptr(T* p) noexcept;
    unique_ptr(unique_ptr&& u) noexcept;
    unique_ptr& operator=(unique_ptr&& r) noexcept;
    /// Give up ownership and return the pointer.
    T* release() noexcept;
    /// Replace the managed object.
    void reset(T* ptr = nullptr) noexcept;
    void swap(unique_ptr& other) noexcept;
    /// The managed pointer, or nullptr.
    T* get() const noexcept;
    explicit operator bool() const noexcept;
    T& operator*() const;
    T* operator->() const noexcept;
    T& operator[](size_t i) const;
};
/// Shared ownership with reference counting.
template <class T> class shared_ptr {
public:
    using element_type = T;
    shared_ptr() noexcept;
    explicit shared_ptr(T* ptr);
    shared_ptr(const shared_ptr& r) noexcept;
    shared_ptr& operator=(const shared_ptr& r) noexcept;
    void reset() noexcept;
    void reset(T* ptr);
    void swap(shared_ptr& r) noexcept;
    T* get() const noexcept;
    T& operator*() const noexcept;
    T* operator->() const noexcept;
    /// Number of shared_ptr instances owning the object.
    long use_count() const noexcept;
    explicit operator bool() const noexcept;
};
/// A non-owning reference to an object managed by shared_ptr.
template <class T> class weak_ptr {
public:
    weak_ptr() noexcept;
    weak_ptr(const shared_ptr<T>& r) noexcept;
    void reset() noexcept;
    long use_count() const noexcept;
    /// True when the object has been deleted.
    bool expired() const noexcept;
    /// A shared_ptr to the object, or an empty one if it expired.
    shared_ptr<T> lock() const noexcept;
};
template <class T> class enable_shared_from_this {
public:
    shared_ptr<T> shared_from_this();
    weak_ptr<T> weak_from_this() noexcept;
};
/// Create an object owned by a unique_ptr.
template <class T, class... Args> unique_ptr<T> make_unique(Args&&... args);
/// Create an object owned by a shared_ptr in a single allocation.
template <class T, class... Args> shared_ptr<T> make_shared(Args&&... args);
template <class T, class U> shared_ptr<T> static_pointer_cast(const shared_ptr<U>& r) noexcept;
template <class T, class U> shared_ptr<T> dynamic_pointer_cast(const shared_ptr<U>& r) noexcept;
template <class T> T* addressof(T& arg) noexcept;
template <class T> struct default_delete { void operator()(T* ptr) const; };
}
"#;

const OPTIONAL: &str = r#"
#include <__core>
namespace std {
struct nullopt_t {};
/// The empty optional.
inline constexpr nullopt_t nullopt;
/// A value that may or may not be present.
template <class T> class optional {
public:
    using value_type = T;
    optional() noexcept;
    optional(nullopt_t) noexcept;
    optional(const T& value);
    optional& operator=(nullopt_t) noexcept;
    const T* operator->() const;
    T* operator->();
    T& operator*();
    const T& operator*() const;
    explicit operator bool() const noexcept;
    /// True when a value is present.
    bool has_value() const noexcept;
    /// The value; throws bad_optional_access when empty.
    T& value();
    const T& value() const;
    /// The value, or `default_value` when empty.
    template <class U> T value_or(U&& default_value) const;
    void reset() noexcept;
    template <class... Args> T& emplace(Args&&... args);
    void swap(optional& other) noexcept;
};
template <class T> optional<T> make_optional(T&& value);
}
"#;

const VARIANT: &str = r#"
#include <__core>
namespace std {
/// A type-safe union holding one of several alternatives.
template <class... Types> class variant {
public:
    variant();
    /// Zero-based index of the held alternative.
    size_t index() const noexcept;
    bool valueless_by_exception() const noexcept;
    template <class T, class... Args> T& emplace(Args&&... args);
    void swap(variant& rhs);
};
struct monostate {};
template <class T, class... Types> bool holds_alternative(const variant<Types...>& v) noexcept;
template <class T, class V> T& get(V& v);
template <class T, class V> T* get_if(V* pv) noexcept;
template <class Visitor, class... Variants> auto visit(Visitor&& vis, Variants&&... vars);
class bad_variant_access {};
}
"#;

const ANY: &str = r#"
#include <__core>
namespace std {
/// A type-safe container for a single value of any copyable type.
class any {
public:
    any() noexcept;
    template <class T> any(T&& value);
    bool has_value() const noexcept;
    void reset() noexcept;
    template <class T, class... Args> T& emplace(Args&&... args);
};
template <class T> T any_cast(const any& operand);
}
"#;

const FUNCTIONAL: &str = r#"
#include <__core>
namespace std {
/// A polymorphic wrapper for any callable with a matching signature.
template <class Signature> class function {
public:
    function() noexcept;
    template <class F> function(F f);
    explicit operator bool() const noexcept;
    void swap(function& other) noexcept;
};
template <class T> class reference_wrapper {
public:
    T& get() const noexcept;
};
template <class T> reference_wrapper<T> ref(T& t) noexcept;
template <class T> reference_wrapper<const T> cref(const T& t) noexcept;
template <class F, class... Args> auto bind(F&& f, Args&&... args);
template <class F, class... Args> auto invoke(F&& f, Args&&... args);
namespace placeholders { extern int _1; extern int _2; extern int _3; }
}
"#;

const ALGORITHM: &str = r#"
#include <__core>
#include <utility>
namespace std {
/// Sort [first, last) in ascending order, or by `comp`.
template <class It> void sort(It first, It last);
template <class It, class Compare> void sort(It first, It last, Compare comp);
template <class It> void stable_sort(It first, It last);
template <class It, class Compare> void stable_sort(It first, It last, Compare comp);
template <class It> void partial_sort(It first, It middle, It last);
template <class It> void nth_element(It first, It nth, It last);
template <class It> bool is_sorted(It first, It last);
/// First element equal to `value`, or `last`.
template <class It, class T> It find(It first, It last, const T& value);
/// First element satisfying `pred`, or `last`.
template <class It, class Pred> It find_if(It first, It last, Pred pred);
template <class It, class Pred> It find_if_not(It first, It last, Pred pred);
template <class It, class T> size_t count(It first, It last, const T& value);
template <class It, class Pred> size_t count_if(It first, It last, Pred pred);
template <class It, class Pred> bool all_of(It first, It last, Pred pred);
template <class It, class Pred> bool any_of(It first, It last, Pred pred);
template <class It, class Pred> bool none_of(It first, It last, Pred pred);
/// Apply `f` to every element.
template <class It, class F> F for_each(It first, It last, F f);
template <class It, class Out> Out copy(It first, It last, Out d_first);
template <class It, class Out, class Pred> Out copy_if(It first, It last, Out d_first, Pred pred);
template <class It, class Out, class F> Out transform(It first, It last, Out d_first, F op);
template <class It, class T> void fill(It first, It last, const T& value);
template <class It, class T> It remove(It first, It last, const T& value);
template <class It, class Pred> It remove_if(It first, It last, Pred pred);
template <class It, class T> void replace(It first, It last, const T& old_value, const T& new_value);
template <class It> It unique(It first, It last);
template <class It> void reverse(It first, It last);
template <class It> It rotate(It first, It middle, It last);
template <class It, class G> void shuffle(It first, It last, G&& g);
/// First position where `value` could be inserted keeping order.
template <class It, class T> It lower_bound(It first, It last, const T& value);
template <class It, class T> It upper_bound(It first, It last, const T& value);
template <class It, class T> bool binary_search(It first, It last, const T& value);
template <class It> It min_element(It first, It last);
template <class It> It max_element(It first, It last);
/// The smaller of two values.
template <class T> const T& min(const T& a, const T& b);
template <class T> T min(initializer_list<T> list);
/// The larger of two values.
template <class T> const T& max(const T& a, const T& b);
template <class T> T max(initializer_list<T> list);
/// `v` limited to [lo, hi].
template <class T> const T& clamp(const T& v, const T& lo, const T& hi);
template <class It1, class It2> bool equal(It1 first1, It1 last1, It2 first2);
template <class It1, class It2> pair<It1, It2> mismatch(It1 first1, It1 last1, It2 first2);
template <class It> bool next_permutation(It first, It last);
template <class It1, class It2> It1 search(It1 first, It1 last, It2 s_first, It2 s_last);
template <class It1, class It2> void iter_swap(It1 a, It2 b);
template <class It> void make_heap(It first, It last);
template <class It> void push_heap(It first, It last);
template <class It> void pop_heap(It first, It last);
}
"#;

const NUMERIC: &str = r#"
#include <__core>
namespace std {
/// Sum of `init` and every element.
template <class It, class T> T accumulate(It first, It last, T init);
template <class It, class T, class Op> T accumulate(It first, It last, T init, Op op);
template <class It, class T> T reduce(It first, It last, T init);
template <class It1, class It2, class T> T inner_product(It1 first1, It1 last1, It2 first2, T init);
template <class It, class Out> Out partial_sum(It first, It last, Out d_first);
template <class It, class Out> Out adjacent_difference(It first, It last, Out d_first);
/// Fill with `value`, `value + 1`, ...
template <class It, class T> void iota(It first, It last, T value);
template <class M, class N> auto gcd(M m, N n);
template <class M, class N> auto lcm(M m, N n);
}
"#;

const ITERATOR: &str = r#"
#include <__core>
namespace std {
template <class It> void advance(It& it, ptrdiff_t n);
template <class It> ptrdiff_t distance(It first, It last);
template <class It> It next(It it, ptrdiff_t n = 1);
template <class It> It prev(It it, ptrdiff_t n = 1);
template <class C> auto begin(C& c);
template <class C> auto end(C& c);
template <class C> auto size(const C& c);
template <class C> auto data(C& c);
template <class C> auto empty(const C& c);
template <class C> class back_insert_iterator {};
template <class C> back_insert_iterator<C> back_inserter(C& c);
template <class C> class insert_iterator {};
template <class C> insert_iterator<C> inserter(C& c, typename C::iterator i);
template <class It> class reverse_iterator {};
template <class It> class move_iterator {};
template <class T> class istream_iterator {};
template <class T> class ostream_iterator {};
}
"#;

const ADAPTERS: &str = r#"
#include <__core>
#include <vector>
#include <deque>
namespace std {
/// LIFO adapter over a container.
template <class T, class Container = deque<T>> class stack {
public:
    using value_type = T;
    using reference = T&;
    using size_type = size_t;
    /// The top element.
    reference top();
    bool empty() const;
    size_type size() const;
    void push(const T& value);
    template <class... Args> void emplace(Args&&... args);
    void pop();
    void swap(stack& other);
};
/// FIFO adapter over a container.
template <class T, class Container = deque<T>> class queue {
public:
    using value_type = T;
    using reference = T&;
    using size_type = size_t;
    reference front();
    reference back();
    bool empty() const;
    size_type size() const;
    void push(const T& value);
    template <class... Args> void emplace(Args&&... args);
    void pop();
    void swap(queue& other);
};
/// A heap: top() is the largest element (by `Compare`).
template <class T, class Container = vector<T>, class Compare = less<T>> class priority_queue {
public:
    using value_type = T;
    using const_reference = const T&;
    using size_type = size_t;
    priority_queue();
    explicit priority_queue(const Compare& compare);
    const_reference top() const;
    bool empty() const;
    size_type size() const;
    void push(const T& value);
    template <class... Args> void emplace(Args&&... args);
    void pop();
};
}
"#;

const BITSET: &str = r#"
#include <string>
namespace std {
/// A fixed-size sequence of N bits.
template <size_t N> class bitset {
public:
    bitset() noexcept;
    bitset(unsigned long long val) noexcept;
    bool operator[](size_t pos) const;
    bool test(size_t pos) const;
    bool all() const noexcept;
    bool any() const noexcept;
    bool none() const noexcept;
    /// Number of set bits.
    size_t count() const noexcept;
    size_t size() const noexcept;
    bitset& set() noexcept;
    bitset& set(size_t pos, bool value = true);
    bitset& reset() noexcept;
    bitset& reset(size_t pos);
    bitset& flip() noexcept;
    bitset& flip(size_t pos);
    string to_string() const;
    unsigned long to_ulong() const;
    unsigned long long to_ullong() const;
};
}
"#;

const IOSFWD: &str = r#"
#include <__core>
namespace std {
class string;
class ios_base {
public:
    typedef int fmtflags;
    typedef int openmode;
    typedef int iostate;
    static const openmode in = 1;
    static const openmode out = 2;
    static const openmode app = 8;
    static const openmode binary = 32;
    static const openmode trunc = 16;
    static const openmode ate = 4;
    static const fmtflags fixed = 4;
    static const fmtflags scientific = 8;
    static const fmtflags hex = 16;
    static const fmtflags dec = 32;
    static const fmtflags boolalpha = 64;
    fmtflags flags() const;
    fmtflags setf(fmtflags flags);
    void unsetf(fmtflags flags);
    long precision() const;
    long precision(long new_precision);
    long width() const;
    long width(long new_width);
    static bool sync_with_stdio(bool sync = true);
};
class ios : public ios_base {
public:
    bool good() const;
    bool eof() const;
    bool fail() const;
    bool bad() const;
    explicit operator bool() const;
    void clear();
    char fill(char ch);
};
/// An output stream.
class ostream : public ios {
public:
    ostream& operator<<(int value);
    ostream& operator<<(long long value);
    ostream& operator<<(double value);
    ostream& operator<<(const void* value);
    ostream& put(char ch);
    ostream& write(const char* s, long count);
    ostream& flush();
    long tellp();
    ostream& seekp(long pos);
};
/// An input stream.
class istream : public ios {
public:
    istream& operator>>(int& value);
    istream& operator>>(double& value);
    int get();
    istream& get(char& ch);
    int peek();
    istream& ignore(long count = 1, int delim = -1);
    istream& read(char* s, long count);
    istream& getline(char* s, long count);
    long gcount() const;
    long tellg();
    istream& seekg(long pos);
    istream& unget();
};
class iostream : public istream, public ostream {};
using wostream = ostream;
using wistream = istream;
}
"#;

const IOSTREAM: &str = r#"
#include <iosfwd>
#include <string>
namespace std {
/// Standard output.
extern ostream cout;
/// Standard error, unbuffered.
extern ostream cerr;
/// Standard error, buffered.
extern ostream clog;
/// Standard input.
extern istream cin;
extern wostream wcout;
extern wistream wcin;
/// Write a newline and flush the stream.
ostream& endl(ostream& os);
ostream& flush(ostream& os);
ostream& ends(ostream& os);
ostream& operator<<(ostream& os, const char* s);
ostream& operator<<(ostream& os, const string& s);
istream& operator>>(istream& is, string& s);
ios_base& hex(ios_base& str);
ios_base& dec(ios_base& str);
ios_base& oct(ios_base& str);
ios_base& fixed(ios_base& str);
ios_base& scientific(ios_base& str);
ios_base& boolalpha(ios_base& str);
}
"#;

const IOMANIP: &str = r#"
#include <iostream>
namespace std {
/// Set the minimum field width for the next output.
int setw(int n);
/// Set floating-point precision.
int setprecision(int n);
int setfill(char c);
int setbase(int base);
}
"#;

const SSTREAM: &str = r#"
#include <iostream>
namespace std {
/// A stream reading from a string.
class istringstream : public istream {
public:
    istringstream();
    explicit istringstream(const string& str);
    string str() const;
    void str(const string& s);
};
/// A stream writing to a string.
class ostringstream : public ostream {
public:
    ostringstream();
    explicit ostringstream(const string& str);
    /// The accumulated contents.
    string str() const;
    void str(const string& s);
};
/// A stream over a string, for reading and writing.
class stringstream : public iostream {
public:
    stringstream();
    explicit stringstream(const string& str);
    string str() const;
    void str(const string& s);
};
}
"#;

const FSTREAM: &str = r#"
#include <iostream>
namespace std {
/// A file opened for reading.
class ifstream : public istream {
public:
    ifstream();
    explicit ifstream(const char* filename, ios_base::openmode mode = ios_base::in);
    explicit ifstream(const string& filename, ios_base::openmode mode = ios_base::in);
    void open(const char* filename, ios_base::openmode mode = ios_base::in);
    void open(const string& filename, ios_base::openmode mode = ios_base::in);
    bool is_open() const;
    void close();
};
/// A file opened for writing.
class ofstream : public ostream {
public:
    ofstream();
    explicit ofstream(const char* filename, ios_base::openmode mode = ios_base::out);
    explicit ofstream(const string& filename, ios_base::openmode mode = ios_base::out);
    void open(const char* filename, ios_base::openmode mode = ios_base::out);
    void open(const string& filename, ios_base::openmode mode = ios_base::out);
    bool is_open() const;
    void close();
};
class fstream : public iostream {
public:
    fstream();
    explicit fstream(const string& filename, ios_base::openmode mode = ios_base::in | ios_base::out);
    void open(const string& filename, ios_base::openmode mode = ios_base::in | ios_base::out);
    bool is_open() const;
    void close();
};
}
"#;

const EXCEPTION: &str = r#"
#include <__core>
namespace std {
/// Base class of standard exceptions.
class exception {
public:
    exception() noexcept;
    virtual ~exception();
    /// Explanatory string.
    virtual const char* what() const noexcept;
};
class bad_alloc : public exception {};
class bad_cast : public exception {};
class bad_optional_access : public exception {};
class exception_ptr {};
exception_ptr current_exception() noexcept;
void rethrow_exception(exception_ptr p);
void terminate() noexcept;
}
"#;

const STDEXCEPT: &str = r#"
#include <exception>
#include <string>
namespace std {
class logic_error : public exception { public: explicit logic_error(const string& what_arg); explicit logic_error(const char* what_arg); };
class invalid_argument : public logic_error { public: explicit invalid_argument(const string& what_arg); };
class domain_error : public logic_error { public: explicit domain_error(const string& what_arg); };
class length_error : public logic_error { public: explicit length_error(const string& what_arg); };
class out_of_range : public logic_error { public: explicit out_of_range(const string& what_arg); };
class runtime_error : public exception { public: explicit runtime_error(const string& what_arg); explicit runtime_error(const char* what_arg); };
class range_error : public runtime_error { public: explicit range_error(const string& what_arg); };
class overflow_error : public runtime_error { public: explicit overflow_error(const string& what_arg); };
class underflow_error : public runtime_error { public: explicit underflow_error(const string& what_arg); };
class system_error : public runtime_error { public: int code() const noexcept; };
}
"#;

const LIMITS: &str = r#"
#include <__core>
namespace std {
/// Properties of arithmetic types.
template <class T> class numeric_limits {
public:
    static constexpr bool is_specialized = true;
    static constexpr bool is_signed = true;
    static constexpr bool is_integer = true;
    static constexpr int digits = 0;
    /// The smallest finite value (smallest positive for floating point).
    static constexpr T min() noexcept;
    /// The largest finite value.
    static constexpr T max() noexcept;
    /// The most negative finite value.
    static constexpr T lowest() noexcept;
    static constexpr T epsilon() noexcept;
    static constexpr T infinity() noexcept;
    static constexpr T quiet_NaN() noexcept;
};
}
"#;

const TYPE_TRAITS: &str = r#"
#include <__core>
namespace std {
template <class T, T v> struct integral_constant { static constexpr T value = v; using value_type = T; };
using true_type = integral_constant<bool, true>;
using false_type = integral_constant<bool, false>;
template <class T, class U> struct is_same { static constexpr bool value = false; };
template <class T> struct is_integral { static constexpr bool value = false; };
template <class T> struct is_floating_point { static constexpr bool value = false; };
template <class T> struct is_arithmetic { static constexpr bool value = false; };
template <class T> struct is_pointer { static constexpr bool value = false; };
template <class T> struct is_reference { static constexpr bool value = false; };
template <class T> struct is_const { static constexpr bool value = false; };
template <class T> struct is_enum { static constexpr bool value = false; };
template <class T> struct is_class { static constexpr bool value = false; };
template <class B, class D> struct is_base_of { static constexpr bool value = false; };
template <class F, class T> struct is_convertible { static constexpr bool value = false; };
template <class T> struct is_trivially_copyable { static constexpr bool value = false; };
template <class T> struct is_default_constructible { static constexpr bool value = false; };
template <class T, class U> inline constexpr bool is_same_v = false;
template <class T> inline constexpr bool is_integral_v = false;
template <class T> inline constexpr bool is_floating_point_v = false;
template <class T> inline constexpr bool is_arithmetic_v = false;
template <class T> inline constexpr bool is_pointer_v = false;
template <class T> inline constexpr bool is_enum_v = false;
template <class T> struct remove_reference { using type = T; };
template <class T> struct remove_const { using type = T; };
template <class T> struct remove_cv { using type = T; };
template <class T> struct decay { using type = T; };
template <class T> struct underlying_type { using type = int; };
template <class T> using remove_reference_t = T;
template <class T> using remove_const_t = T;
template <class T> using remove_cv_t = T;
template <class T> using remove_cvref_t = T;
template <class T> using decay_t = T;
template <class T> using underlying_type_t = int;
template <bool B, class T = void> struct enable_if { using type = T; };
template <bool B, class T = void> using enable_if_t = T;
template <bool B, class T, class F> struct conditional { using type = T; };
template <bool B, class T, class F> using conditional_t = T;
template <class... T> using void_t = void;
template <class T> using add_pointer_t = T*;
template <class F, class... Args> struct invoke_result { using type = void; };
template <class F, class... Args> using invoke_result_t = void;
template <class... T> using common_type_t = void;
}
"#;

const CHRONO: &str = r#"
#include <__core>
namespace std {
namespace chrono {
/// A time interval: a count of ticks.
template <class Rep, class Period = void> class duration {
public:
    using rep = Rep;
    duration();
    explicit duration(const Rep& r);
    /// Number of ticks.
    rep count() const;
    static duration zero() noexcept;
};
using nanoseconds = duration<long long>;
using microseconds = duration<long long>;
using milliseconds = duration<long long>;
using seconds = duration<long long>;
using minutes = duration<long long>;
using hours = duration<long long>;
/// A point in time measured by a clock.
template <class Clock, class Duration = typename Clock::duration> class time_point {
public:
    using duration = Duration;
    time_point();
    /// Time since the clock's epoch.
    duration time_since_epoch() const;
};
/// A monotonic clock for measuring intervals.
class steady_clock {
public:
    using duration = nanoseconds;
    using time_point = chrono::time_point<steady_clock, nanoseconds>;
    static time_point now() noexcept;
};
/// Wall-clock time.
class system_clock {
public:
    using duration = nanoseconds;
    using time_point = chrono::time_point<system_clock, nanoseconds>;
    static time_point now() noexcept;
    static long long to_time_t(const time_point& t) noexcept;
};
using high_resolution_clock = steady_clock;
/// Convert a duration to another unit, truncating.
template <class To, class Rep, class Period> To duration_cast(const duration<Rep, Period>& d);
}
inline namespace literals { inline namespace chrono_literals {
chrono::milliseconds operator""ms(unsigned long long ms);
chrono::seconds operator""s(unsigned long long s);
} }
}
"#;

const THREAD: &str = r#"
#include <__core>
#include <chrono>
namespace std {
/// A thread of execution. Join or detach it before destruction.
class thread {
public:
    class id {};
    thread() noexcept;
    template <class F, class... Args> explicit thread(F&& f, Args&&... args);
    thread(thread&& other) noexcept;
    thread& operator=(thread&& other) noexcept;
    bool joinable() const noexcept;
    id get_id() const noexcept;
    /// Wait for the thread to finish.
    void join();
    void detach();
    static unsigned hardware_concurrency() noexcept;
};
/// A thread that joins automatically and supports stop requests.
class jthread {
public:
    template <class F, class... Args> explicit jthread(F&& f, Args&&... args);
    bool joinable() const noexcept;
    void join();
    void detach();
    bool request_stop() noexcept;
};
namespace this_thread {
thread::id get_id() noexcept;
void yield() noexcept;
/// Block for at least the given duration.
template <class Rep, class Period> void sleep_for(const chrono::duration<Rep, Period>& d);
template <class Clock, class Duration> void sleep_until(const chrono::time_point<Clock, Duration>& t);
}
}
"#;

const MUTEX: &str = r#"
#include <__core>
namespace std {
/// Mutual exclusion. Prefer lock_guard or unique_lock over lock()/unlock().
class mutex {
public:
    mutex() noexcept;
    void lock();
    bool try_lock();
    void unlock();
};
class recursive_mutex { public: void lock(); bool try_lock(); void unlock(); };
class timed_mutex { public: void lock(); bool try_lock(); void unlock(); };
class shared_mutex { public: void lock(); void unlock(); void lock_shared(); void unlock_shared(); };
/// Locks a mutex for the lifetime of the guard.
template <class Mutex> class lock_guard {
public:
    explicit lock_guard(Mutex& m);
};
/// A movable lock that can be released and re-acquired.
template <class Mutex> class unique_lock {
public:
    unique_lock() noexcept;
    explicit unique_lock(Mutex& m);
    void lock();
    bool try_lock();
    void unlock();
    bool owns_lock() const noexcept;
    Mutex* mutex() const noexcept;
    Mutex* release() noexcept;
};
template <class Mutex> class shared_lock { public: explicit shared_lock(Mutex& m); void unlock(); };
template <class... Mutexes> class scoped_lock { public: explicit scoped_lock(Mutexes&... m); };
struct once_flag {};
template <class F, class... Args> void call_once(once_flag& flag, F&& f, Args&&... args);
/// Wait for a notification while holding a unique_lock.
class condition_variable {
public:
    void notify_one() noexcept;
    void notify_all() noexcept;
    void wait(unique_lock<mutex>& lock);
    template <class Pred> void wait(unique_lock<mutex>& lock, Pred pred);
    template <class Rep, class Period> bool wait_for(unique_lock<mutex>& lock, const chrono::duration<Rep, Period>& d);
};
}
"#;

const ATOMIC: &str = r#"
#include <__core>
namespace std {
enum class memory_order { relaxed, consume, acquire, release, acq_rel, seq_cst };
inline constexpr memory_order memory_order_relaxed = memory_order::relaxed;
inline constexpr memory_order memory_order_acquire = memory_order::acquire;
inline constexpr memory_order memory_order_release = memory_order::release;
inline constexpr memory_order memory_order_seq_cst = memory_order::seq_cst;
/// A value accessed without data races.
template <class T> struct atomic {
    using value_type = T;
    atomic() noexcept;
    atomic(T desired) noexcept;
    T operator=(T desired) noexcept;
    /// Atomically read the value.
    T load(memory_order order = memory_order::seq_cst) const noexcept;
    /// Atomically replace the value.
    void store(T desired, memory_order order = memory_order::seq_cst) noexcept;
    T exchange(T desired, memory_order order = memory_order::seq_cst) noexcept;
    bool compare_exchange_weak(T& expected, T desired) noexcept;
    bool compare_exchange_strong(T& expected, T desired) noexcept;
    T fetch_add(T arg, memory_order order = memory_order::seq_cst) noexcept;
    T fetch_sub(T arg, memory_order order = memory_order::seq_cst) noexcept;
    T fetch_and(T arg, memory_order order = memory_order::seq_cst) noexcept;
    T fetch_or(T arg, memory_order order = memory_order::seq_cst) noexcept;
    bool is_lock_free() const noexcept;
    operator T() const noexcept;
};
using atomic_bool = atomic<bool>;
using atomic_int = atomic<int>;
using atomic_size_t = atomic<size_t>;
struct atomic_flag { bool test_and_set() noexcept; void clear() noexcept; };
}
"#;

const FUTURE: &str = r#"
#include <__core>
#include <chrono>
namespace std {
/// The result of an asynchronous operation.
template <class T> class future {
public:
    /// Wait for and return the result.
    T get();
    bool valid() const noexcept;
    void wait() const;
    template <class Rep, class Period> int wait_for(const chrono::duration<Rep, Period>& d) const;
};
template <class T> class shared_future { public: const T& get() const; bool valid() const noexcept; void wait() const; };
template <class T> class promise {
public:
    future<T> get_future();
    void set_value(const T& value);
    void set_exception(exception_ptr p);
};
enum class launch { async = 1, deferred = 2 };
/// Run a function asynchronously and return a future for its result.
template <class F, class... Args> auto async(F&& f, Args&&... args);
template <class F, class... Args> auto async(launch policy, F&& f, Args&&... args);
}
"#;

const RANDOM: &str = r#"
#include <__core>
namespace std {
/// Mersenne Twister engine producing 32-bit values.
class mt19937 {
public:
    using result_type = unsigned int;
    mt19937();
    explicit mt19937(unsigned int seed);
    void seed(unsigned int value);
    result_type operator()();
    void discard(unsigned long long z);
    static constexpr result_type min();
    static constexpr result_type max();
};
class mt19937_64 { public: using result_type = unsigned long long; mt19937_64(); explicit mt19937_64(unsigned long long seed); result_type operator()(); void seed(unsigned long long value); };
using default_random_engine = mt19937;
/// A non-deterministic random source, used for seeding.
class random_device { public: using result_type = unsigned int; random_device(); result_type operator()(); double entropy() const noexcept; };
/// Integers uniformly distributed on [a, b].
template <class IntType = int> class uniform_int_distribution {
public:
    using result_type = IntType;
    uniform_int_distribution(IntType a, IntType b);
    template <class Gen> result_type operator()(Gen& g);
    result_type a() const;
    result_type b() const;
};
/// Reals uniformly distributed on [a, b).
template <class RealType = double> class uniform_real_distribution {
public:
    using result_type = RealType;
    uniform_real_distribution(RealType a, RealType b);
    template <class Gen> result_type operator()(Gen& g);
};
template <class RealType = double> class normal_distribution {
public:
    using result_type = RealType;
    normal_distribution(RealType mean, RealType stddev);
    template <class Gen> result_type operator()(Gen& g);
};
class bernoulli_distribution { public: using result_type = bool; explicit bernoulli_distribution(double p); template <class Gen> bool operator()(Gen& g); };
}
"#;

const REGEX: &str = r#"
#include <string>
namespace std {
/// A regular expression (ECMAScript syntax by default).
class regex {
public:
    regex();
    explicit regex(const char* s);
    explicit regex(const string& s);
    unsigned mark_count() const;
};
class ssub_match { public: bool matched; string str() const; long length() const; };
/// Results of a regex match: m[0] is the whole match, m[i] the groups.
class smatch {
public:
    bool empty() const;
    size_t size() const;
    ssub_match operator[](size_t n) const;
    string str(size_t n = 0) const;
    long position(size_t n = 0) const;
    long length(size_t n = 0) const;
    string prefix() const;
    string suffix() const;
};
using cmatch = smatch;
bool regex_match(const string& s, smatch& m, const regex& e);
bool regex_match(const string& s, const regex& e);
bool regex_search(const string& s, smatch& m, const regex& e);
bool regex_search(const string& s, const regex& e);
string regex_replace(const string& s, const regex& e, const string& fmt);
class sregex_iterator {};
}
"#;

const FILESYSTEM: &str = r#"
#include <string>
namespace std {
namespace filesystem {
/// A filesystem path.
class path {
public:
    path();
    path(const char* source);
    path(const string& source);
    path& operator/=(const path& p);
    path& append(const path& p);
    path& replace_extension(const path& replacement = path());
    path& replace_filename(const path& replacement);
    path& remove_filename();
    /// Native string form.
    string string() const;
    std::string generic_string() const;
    const char* c_str() const noexcept;
    path root_name() const;
    path root_path() const;
    path parent_path() const;
    /// The final component.
    path filename() const;
    /// The filename without its extension.
    path stem() const;
    /// The extension including the dot.
    path extension() const;
    bool empty() const noexcept;
    bool has_extension() const;
    bool has_filename() const;
    bool is_absolute() const;
    bool is_relative() const;
    path lexically_normal() const;
    path lexically_relative(const path& base) const;
};
path operator/(const path& lhs, const path& rhs);
class directory_entry {
public:
    const filesystem::path& path() const noexcept;
    bool exists() const;
    bool is_regular_file() const;
    bool is_directory() const;
    unsigned long long file_size() const;
};
/// Iterate the entries of one directory.
class directory_iterator {
public:
    directory_iterator();
    explicit directory_iterator(const path& p);
    const directory_entry& operator*() const;
    const directory_entry* operator->() const;
    directory_iterator& operator++();
};
directory_iterator begin(directory_iterator iter) noexcept;
directory_iterator end(directory_iterator iter) noexcept;
class recursive_directory_iterator {
public:
    recursive_directory_iterator();
    explicit recursive_directory_iterator(const path& p);
    const directory_entry& operator*() const;
    const directory_entry* operator->() const;
    int depth() const;
};
bool exists(const path& p);
bool is_regular_file(const path& p);
bool is_directory(const path& p);
bool create_directory(const path& p);
bool create_directories(const path& p);
bool remove(const path& p);
unsigned long long remove_all(const path& p);
void rename(const path& old_p, const path& new_p);
bool copy_file(const path& from, const path& to);
void copy(const path& from, const path& to);
unsigned long long file_size(const path& p);
path current_path();
void current_path(const path& p);
path absolute(const path& p);
path canonical(const path& p);
path relative(const path& p, const path& base = current_path());
path temp_directory_path();
class filesystem_error {};
}
}
"#;

const FORMAT: &str = r#"
#include <string>
namespace std {
/// Format arguments into a string using `{}` replacement fields.
template <class... Args> string format(const char* fmt, Args&&... args);
template <class... Args> string vformat(const char* fmt, Args&&... args);
template <class Out, class... Args> Out format_to(Out out, const char* fmt, Args&&... args);
/// Print formatted output to stdout.
template <class... Args> void print(const char* fmt, Args&&... args);
/// Print formatted output and a newline to stdout.
template <class... Args> void println(const char* fmt, Args&&... args);
}
"#;

const COMPLEX: &str = r#"
#include <__core>
namespace std {
/// A complex number.
template <class T> class complex {
public:
    complex(const T& re = T(), const T& im = T());
    T real() const;
    T imag() const;
};
template <class T> T abs(const complex<T>& z);
template <class T> T arg(const complex<T>& z);
template <class T> T norm(const complex<T>& z);
template <class T> complex<T> conj(const complex<T>& z);
template <class T> complex<T> polar(const T& r, const T& theta = T());
}
"#;

const CMATH_CPP: &str = r#"
#include <math.h>
namespace std {
float abs(float x);
double abs(double x);
int abs(int n);
long long abs(long long n);
template <class T> T lerp(T a, T b, T t) noexcept;
}
"#;

/// Template parts expanded into containers: name, extra members.
fn container(name: &str, doc: &str, head: &str, parts: &[&str]) -> String {
    let mut out = format!("/// {doc}\n{head} class {name} {{\npublic:\n");
    for p in parts {
        out.push_str(p);
    }
    out.push_str("};\n");
    out.replace("$S", name)
}

pub fn headers() -> Vec<(&'static str, String)> {
    let mut v: Vec<(&'static str, String)> = Vec::new();
    let plain: &[(&str, &str)] = &[
        ("stddef.h", STDDEF),
        ("stdint.h", STDINT),
        ("limits.h", LIMITS_H),
        ("float.h", FLOAT_H),
        ("stdbool.h", STDBOOL),
        ("stdarg.h", STDARG),
        ("assert.h", ASSERT_H),
        ("errno.h", ERRNO_H),
        ("stdio.h", STDIO),
        ("stdlib.h", STDLIB),
        ("string.h", STRING_H),
        ("ctype.h", CTYPE),
        ("math.h", MATH),
        ("time.h", TIME_H),
        ("signal.h", SIGNAL),
        ("setjmp.h", SETJMP),
        ("wchar.h", WCHAR),
        ("__core", CPP_CORE),
        ("utility", UTILITY),
        ("tuple", TUPLE),
        ("string_view", STRING_VIEW),
        ("array", ARRAY),
        ("span", SPAN),
        ("memory", MEMORY),
        ("optional", OPTIONAL),
        ("variant", VARIANT),
        ("any", ANY),
        ("functional", FUNCTIONAL),
        ("algorithm", ALGORITHM),
        ("numeric", NUMERIC),
        ("iterator", ITERATOR),
        ("stack", ADAPTERS),
        ("bitset", BITSET),
        ("iosfwd", IOSFWD),
        ("iostream", IOSTREAM),
        ("iomanip", IOMANIP),
        ("sstream", SSTREAM),
        ("fstream", FSTREAM),
        ("exception", EXCEPTION),
        ("stdexcept", STDEXCEPT),
        ("limits", LIMITS),
        ("type_traits", TYPE_TRAITS),
        ("chrono", CHRONO),
        ("thread", THREAD),
        ("mutex", MUTEX),
        ("atomic", ATOMIC),
        ("future", FUTURE),
        ("random", RANDOM),
        ("regex", REGEX),
        ("filesystem", FILESYSTEM),
        ("format", FORMAT),
        ("complex", COMPLEX),
        ("cmath", CMATH_CPP),
    ];
    for &(n, t) in plain {
        v.push((n, t.to_string()));
    }
    let string = format!(
        "{}{}{}",
        STRING.replace("$S", "string").replace("$C", "char"),
        STRING[STRING.find("namespace std {").unwrap()..]
            .replace("$S", "wstring")
            .replace("$C", "wchar_t")
            .replacen("#include", "//", 3)
            .replacen("namespace std {", "", 1),
        STRING_TAIL
    );
    v.push(("string", string));
    let seq = |name: &str, text: &str| text.replace("$SEQ", &SEQUENCE.replace("$S", name));
    v.push(("vector", seq("vector", VECTOR)));
    v.push(("deque", seq("deque", DEQUE)));
    v.push(("list", seq("list", LIST)));
    let map = format!(
        "#include <__core>\n#include <utility>\nnamespace std {{\n{}{}{}{}}}\n",
        container(
            "map",
            "A sorted map from unique keys to values.",
            "template <class Key, class T, class Compare = less<Key>, class Allocator = allocator<pair<const Key, T>>>",
            &[MAPPED, ASSOC, MAPPED_ACCESS, ORDERED]
        ),
        container(
            "multimap",
            "A sorted map allowing duplicate keys.",
            "template <class Key, class T, class Compare = less<Key>, class Allocator = allocator<pair<const Key, T>>>",
            &[MAPPED, ASSOC, ORDERED]
        ),
        "",
        ""
    );
    v.push(("map", map));
    let umap = format!(
        "#include <__core>\n#include <utility>\nnamespace std {{\n{}{}}}\n",
        container(
            "unordered_map",
            "A hash map from unique keys to values.",
            "template <class Key, class T, class Hash = hash<Key>, class KeyEqual = equal_to<Key>, class Allocator = allocator<pair<const Key, T>>>",
            &[MAPPED, ASSOC, MAPPED_ACCESS, UNORDERED]
        ),
        container(
            "unordered_multimap",
            "A hash map allowing duplicate keys.",
            "template <class Key, class T, class Hash = hash<Key>, class KeyEqual = equal_to<Key>, class Allocator = allocator<pair<const Key, T>>>",
            &[MAPPED, ASSOC, UNORDERED]
        ),
    );
    v.push(("unordered_map", umap));
    let set = format!(
        "#include <__core>\n#include <utility>\nnamespace std {{\n{}{}}}\n",
        container(
            "set",
            "A sorted set of unique keys.",
            "template <class Key, class Compare = less<Key>, class Allocator = allocator<Key>>",
            &[SETTED, ASSOC, ORDERED]
        ),
        container(
            "multiset",
            "A sorted collection allowing duplicate keys.",
            "template <class Key, class Compare = less<Key>, class Allocator = allocator<Key>>",
            &[SETTED, ASSOC, ORDERED]
        ),
    );
    v.push(("set", set));
    let uset = format!(
        "#include <__core>\n#include <utility>\nnamespace std {{\n{}{}}}\n",
        container(
            "unordered_set",
            "A hash set of unique keys.",
            "template <class Key, class Hash = hash<Key>, class KeyEqual = equal_to<Key>, class Allocator = allocator<Key>>",
            &[SETTED, ASSOC, UNORDERED]
        ),
        container(
            "unordered_multiset",
            "A hash collection allowing duplicate keys.",
            "template <class Key, class Hash = hash<Key>, class KeyEqual = equal_to<Key>, class Allocator = allocator<Key>>",
            &[SETTED, ASSOC, UNORDERED]
        ),
    );
    v.push(("unordered_set", uset));
    v
}

/// Other spellings of the same headers.
pub const ALIASES: &[(&str, &str)] = &[
    ("cstddef", "stddef.h"),
    ("cstdint", "stdint.h"),
    ("climits", "limits.h"),
    ("cfloat", "float.h"),
    ("cstdbool", "stdbool.h"),
    ("cstdarg", "stdarg.h"),
    ("cassert", "assert.h"),
    ("cerrno", "errno.h"),
    ("cstdio", "stdio.h"),
    ("cstdlib", "stdlib.h"),
    ("cstring", "string.h"),
    ("cctype", "ctype.h"),
    ("ctime", "time.h"),
    ("csignal", "signal.h"),
    ("csetjmp", "setjmp.h"),
    ("cwchar", "wchar.h"),
    ("inttypes.h", "stdint.h"),
    ("cinttypes", "stdint.h"),
    ("malloc.h", "stdlib.h"),
    ("memory.h", "string.h"),
    ("queue", "stack"),
    ("forward_list", "list"),
    ("initializer_list", "__core"),
    ("istream", "iostream"),
    ("ostream", "iostream"),
    ("ios", "iosfwd"),
    ("streambuf", "iosfwd"),
    ("condition_variable", "mutex"),
    ("shared_mutex", "mutex"),
    ("print", "format"),
    ("string.h++", "string"),
    ("compare", "utility"),
    ("concepts", "type_traits"),
    ("new", "__core"),
    ("cstdalign", "stddef.h"),
    ("ranges", "algorithm"),
];

/// Standard headers that are not modelled; including them is not an error.
pub fn is_known_system_header(path: &str) -> bool {
    const KNOWN: &[&str] = &[
        "typeinfo",
        "typeindex",
        "locale",
        "codecvt",
        "valarray",
        "scoped_allocator",
        "memory_resource",
        "charconv",
        "execution",
        "numbers",
        "bit",
        "source_location",
        "stop_token",
        "semaphore",
        "latch",
        "barrier",
        "coroutine",
        "syncstream",
        "spanstream",
        "stacktrace",
        "expected",
        "flat_map",
        "flat_set",
        "mdspan",
        "generator",
        "version",
        "cuchar",
        "cwctype",
        "wctype.h",
        "uchar.h",
        "locale.h",
        "clocale",
        "cfenv",
        "fenv.h",
        "ciso646",
        "iso646.h",
        "stdalign.h",
        "stdnoreturn.h",
        "threads.h",
        "stdatomic.h",
        "complex.h",
        "tgmath.h",
        "ctgmath",
        "ccomplex",
        "cstdalign",
    ];
    KNOWN.contains(&path)
}
