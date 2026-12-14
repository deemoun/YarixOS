int parse_document(void);
int main(void) { return parse_document(); }

int tolower(int c) { return c >= 'A' && c <= 'Z' ? c + ('a' - 'A') : c; }
