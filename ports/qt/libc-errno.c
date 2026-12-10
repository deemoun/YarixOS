/* musl's internal errno accessor and the guest SDK share one per-thread cell. */
extern int *__yarix_errno(void);
int *___errno_location(void) { return __yarix_errno(); }
#undef __errno_location
int *__errno_location(void) { return __yarix_errno(); }
