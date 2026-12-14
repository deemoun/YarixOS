extern "C" int units(int);
template<int Bonus> struct Score {
    int operator()(int n) const { return units(n) + Bonus; }
};
extern "C" int score(int n) { return Score<2>{}(n); }
