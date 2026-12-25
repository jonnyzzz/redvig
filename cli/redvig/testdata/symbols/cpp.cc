// A sample.
#include <vector>
#include "shop/store.h"
#define CHECK(x) (x)

using namespace std;
class Later;

namespace shop::model {
namespace {
const int kLimit = 10;
int helper(int size) { return size + kLimit; }
}

template <typename T, int N = 1>
class Shop final : public store::Base<T>, private Closeable {
 public:
  explicit Shop(int size) : size_(size), items_{} {}
  Shop(const Shop&) = delete;
  virtual ~Shop();
  static Shop* create(T item);
  virtual void open(const Item& item, int mode = kLimit) const = 0;
  template <class U> U convert(U&& u) { return std::move(u); }
  bool operator==(const Shop& other) const { return size_ == other.size_; }
  T& first() { return items_[0]; }
  using Items = std::vector<T>;
  enum class Mode { Read, Write = 2 };
  struct Inner { int depth; };
  int (*callback)(int code);
 private:
  int size_ = 0, spare_;
  Items items_;
  static int count;
  Item& ref_;
};

template <typename T> int Shop<T>::count = 0;
template <typename T>
void Shop<T>::open(const Item& item, int mode) const {
  auto total = helper(mode);
  for (const auto& [key, value] : items_) total += key.size();
  auto add = [&total, this](int extra) { return total + extra; };
  item.close(add(1));
  this->template convert<int>(3);
  std::unique_ptr<Item> p(new Item(total));
  Till::ring(p->name);
  try { store::db::save<T>(item); } catch (const Error& e) { log(e); }
  if (auto found = find(item); found) CHECK(found);
}
Till::~Till() {}
void store::Till::ring(const char* name) {}
std::ostream& operator<<(std::ostream& out, const Till& till);

static int hidden() { return 0; }
extern "C" { int c_open(const char* path); }
concept_t<int> value;
template <typename T> concept Small = sizeof(T) < 8;
typedef struct { int x; } Point;
enum Color { Red };
constexpr double kRate = 0.5;
template <> struct Hash<Point> { size_t operator()(const Point& p) const; };
struct Point Global::*pointer;
}  // namespace shop::model

// Macros where the grammar has none.
namespace macros {
SHOP_NAMESPACE_BEGIN

// About it.
class SHOP_EXPORT SHOP_ALIGNED(kRate) Marked final : public Base {
  Q_OBJECT
 public:
  SHOP_CONST_FUNCTION bool ready() const;
 private:
  int size_ SHOP_GUARDED_BY(lock_) = 0;
};
SHOP_API extern const char kNames[];
// Names that look like macros.
class HTTP_CLIENT final : public Base {};
struct HTTP_SERVER final {};
class SHOP_API Last_Shop final {};
class SHOP_API finality {};
SHOP_NAMESPACE_END
}

int broken( {
}

int last(Point p) { return p.x; }
