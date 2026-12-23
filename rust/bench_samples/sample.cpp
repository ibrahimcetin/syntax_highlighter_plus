#include <iostream>
#include <vector>

#define SQUARE(x) ((x) * (x))

namespace app {

template <typename T, std::size_t N = 4>
class Buffer final : public Base<T> {
 public:
  explicit Buffer(std::vector<T> data) : data_(std::move(data)) {}
  virtual ~Buffer() = default;

  // Sums all elements
  [[nodiscard]] constexpr T sum() const noexcept {
    T total{};
    for (const auto& v : data_) total += static_cast<T>(v * 1.5f);
    return total;
  }

 private:
  std::vector<T> data_;
};

}  // namespace app

int main(int argc, char** argv) {
  auto buffer = app::Buffer<int>({1, 2, 0xFF});
  std::cout << "sum: " << buffer.sum() << SQUARE(3) << '\n';
  return argc > 1 ? 1 : 0;
}
