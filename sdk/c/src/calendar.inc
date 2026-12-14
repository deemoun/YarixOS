// The RTC is UTC. Local time uses the configured fixed offset.
struct tm *gmtime_r(const time_t *input, struct tm *out) {
    long days = *input / 86400, secs = *input % 86400;
    if (secs < 0) { secs += 86400; --days; }
    int weekday = ((days % 7) + 11) % 7;
    // Gregorian cycles starting on 1 January 2000.
    days -= 10957;
    long era = days / 146097;
    days %= 146097;
    if (days < 0) { days += 146097; --era; }
    long year = 2000 + 400 * era;
    int leap;
    for (;;) {
        leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
        if (days < 365 + leap) break;
        days -= 365 + leap;
        ++year;
    }
    if (year - 1900 < INT_MIN || year - 1900 > INT_MAX) {
        errno = EOVERFLOW;
        return NULL;
    }
    int yday = days, month = 0;
    const int lengths[] = {31,28+leap,31,30,31,30,31,31,30,31,30,31};
    while (days >= lengths[month]) days -= lengths[month++];
    *out = (struct tm){secs%60, secs/60%60, secs/3600, days+1, month,
                       year-1900, weekday, yday, 0};
    return out;
}
extern long yarix_timezone_seconds(void);
struct tm *localtime_r(const time_t *t, struct tm *out) {
    time_t local;
    if (__builtin_add_overflow(*t,yarix_timezone_seconds(),&local)) {
        errno=EOVERFLOW;
        return NULL;
    }
    return gmtime_r(&local,out);
}
struct tm *gmtime(const time_t *t) {
    static struct tm result;
    return gmtime_r(t,&result);
}
struct tm *localtime(const time_t *t) {
    static struct tm result;
    return localtime_r(t,&result);
}
long labs(long x) { return x < 0 ? -x : x; }

int clock_settime(clockid_t id, const struct timespec *value) {
    if (id != CLOCK_REALTIME || !value || value->tv_nsec < 0 ||
        value->tv_nsec >= 1000000000) return time_error(EINVAL);
    // The native SDK has no capability to set the system wall clock.
    return time_error(EPERM);
}

unsigned alarm(unsigned secs) {
    static pthread_mutex_t lock = PTHREAD_MUTEX_INITIALIZER;
    static timer_t id;
    static pid_t owner;
    pthread_mutex_lock(&lock);
    if (owner != getpid()) {
        struct sigevent event = {.sigev_notify=SIGEV_SIGNAL, .sigev_signo=SIGALRM};
        if (!secs || timer_create(CLOCK_MONOTONIC,&event,&id)) {
            pthread_mutex_unlock(&lock);
            return 0;
        }
        owner = getpid();
    }
    struct itimerspec next = {.it_value={secs,0}}, prev = {0};
    timer_settime(id,0,&next,&prev);
    pthread_mutex_unlock(&lock);
    return prev.it_value.tv_sec + !!prev.it_value.tv_nsec;
}

double difftime(time_t end, time_t begin) {
    return end>=begin ? (double)((unsigned long)end-(unsigned long)begin)
                      : -(double)((unsigned long)begin-(unsigned long)end);
}
static long floor_div(long x,long d) { return x/d-(x%d<0); }
time_t mktime(struct tm *in) {
    // March-based Gregorian years put the leap day at the end.
    long shift=floor_div((long)in->tm_mon-2,12);
    long year=(long)in->tm_year+1900+shift;
    long month=(long)in->tm_mon-2-12*shift;
    long days=365*year+floor_div(year,4)-floor_div(year,100)+floor_div(year,400)
        +(153*month+2)/5+in->tm_mday-1-719468;
    time_t value=days*86400+3600L*in->tm_hour+60L*in->tm_min+in->tm_sec-yarix_timezone_seconds();
    return localtime_r(&value,in) ? value : -1;
}
char *asctime_r(const struct tm *t,char *buf) {
    static const char *const days[]={"Sun","Mon","Tue","Wed","Thu","Fri","Sat"};
    static const char *const months[]={"Jan","Feb","Mar","Apr","May","Jun","Jul","Aug","Sep","Oct","Nov","Dec"};
    if ((unsigned)t->tm_wday>=7 || (unsigned)t->tm_mon>=12) { errno=EINVAL; return NULL; }
    if (t->tm_year < -1900 || t->tm_year>8099 ||
        snprintf(buf,26,"%s %s %2d %02d:%02d:%02d %04d\n",days[t->tm_wday],months[t->tm_mon],
                 t->tm_mday,t->tm_hour,t->tm_min,t->tm_sec,t->tm_year+1900)!=25) {
        errno=EOVERFLOW;
        return NULL;
    }
    return buf;
}
char *ctime_r(const time_t *t,char *buf) {
    struct tm tm;
    return localtime_r(t,&tm) ? asctime_r(&tm,buf) : NULL;
}
char *asctime(const struct tm *tm) {
    static char buf[26];
    return asctime_r(tm,buf);
}
char *ctime(const time_t *t) {
    struct tm tm;
    return localtime_r(t,&tm) ? asctime(&tm) : NULL;
}
