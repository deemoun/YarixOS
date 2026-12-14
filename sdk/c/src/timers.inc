#include <pthread.h>
#include <signal.h>
#include <sched.h>

static int time_error(int e) { errno = e; return -1; }
unsigned sleep(unsigned seconds) {
    struct timespec delay = {seconds,0}, left = delay;
    pthread_testcancel();
    int rc = nanosleep(&delay,&left);
    pthread_testcancel();
    return rc ? left.tv_sec + !!left.tv_nsec : 0;
}
extern int yarix_sched_target(bool, uint64_t, uint64_t);
int sched_get_priority_min(int policy) {
    if (policy == SCHED_FIFO || policy == SCHED_RR) return 1;
    return policy == SCHED_OTHER ? 0 : time_error(EINVAL);
}
int sched_get_priority_max(int policy) {
    if (policy == SCHED_FIFO || policy == SCHED_RR) return 99;
    return policy == SCHED_OTHER ? 0 : time_error(EINVAL);
}
static int sched_mode(pid_t pid) {
    if (pid < 0) return time_error(EINVAL);
    return yarix_sched_target(false,0,pid);
}
int sched_getscheduler(pid_t pid) {
    int mode = sched_mode(pid);
    return mode < 0 ? -1 : mode & 255;
}
int sched_getparam(pid_t pid, struct sched_param *out) {
    if (!out) return time_error(EINVAL);
    int mode = sched_mode(pid);
    if (mode < 0) return -1;
    out->sched_priority = mode >> 8;
    return 0;
}
int sched_setscheduler(pid_t pid, int policy, const struct sched_param *p) {
    if (!p || pid < 0) return time_error(EINVAL);
    if (sched_mode(pid) < 0) return -1;
    int min = sched_get_priority_min(policy);
    if (min < 0 || p->sched_priority < min || p->sched_priority > sched_get_priority_max(policy))
        return time_error(EINVAL);
    int old = yarix_sched_target(true,policy | (p->sched_priority << 8),pid);
    return old < 0 ? -1 : old & 255;
}
int sched_setparam(pid_t pid, const struct sched_param *p) {
    int mode = sched_getscheduler(pid);
    if (mode < 0) return -1;
    return sched_setscheduler(pid,mode,p) < 0 ? -1 : 0;
}

int clock_getres(clockid_t id, struct timespec *out) {
    if (id < 0 || id > CLOCK_THREAD_CPUTIME_ID) return time_error(EINVAL);
    long ns = 1;
#ifdef __x86_64__
    ns = 10000000; // All four PC clocks use the same 10 ms tick.
#endif
    if (out) *out = (struct timespec){0,ns};
    return 0;
}

// One sleeping worker per process while timers are armed. Changes advance
// the futex sequence so an earlier deadline cannot get lost before sleep.
#define TIMER_COUNT 32
#define NS_SECOND 1000000000LL
struct native_timer {
    int id, clock, overrun;
    uintptr_t owner;
    pthread_t thread;
    long deadline, interval;
    struct sigevent event;
};
static struct native_timer timers[TIMER_COUNT];
static pthread_mutex_t timer_lock = PTHREAD_MUTEX_INITIALIZER;
static uint32_t timer_sequence;
static int timer_running, timer_generation;
static long to_ns(struct timespec t) {
    if (t.tv_sec < 0 || t.tv_nsec < 0 || t.tv_nsec >= NS_SECOND ||
        t.tv_sec > (INT64_MAX - t.tv_nsec)/NS_SECOND) return -1;
    return t.tv_sec * NS_SECOND + t.tv_nsec;
}
static struct timespec from_ns(long n) {
    return (struct timespec){n/NS_SECOND,n%NS_SECOND};
}
static long timer_now(int clock) {
    struct timespec ts;
    return clock_gettime(clock,&ts) ? -1 : to_ns(ts);
}
static void timer_changed(void) {
    __atomic_add_fetch(&timer_sequence,1,__ATOMIC_RELEASE);
    yarix_wake_word(&timer_sequence,1);
}
static void *timer_callback(void *arg) {
    struct sigevent event = *(struct sigevent *)arg;
    free(arg);
    event.sigev_notify_function(event.sigev_value);
    return NULL;
}
static void timer_dispatch(struct sigevent event) {
    if (event.sigev_notify == SIGEV_SIGNAL) {
        raise(event.sigev_signo);
    } else if (event.sigev_notify == SIGEV_THREAD) {
        struct sigevent *copy = malloc(sizeof *copy);
        if (!copy) return;
        *copy = event;
        pthread_t callback;
        pthread_attr_t attr = {.detached=PTHREAD_CREATE_DETACHED};
        if (pthread_create(&callback,&attr,timer_callback,copy)) free(copy);
    }
}
extern int yarix_timer_queue(uintptr_t, int);
// Caller holds timer_lock. A delayed wake may cover several periods.
static int timer_expire(struct native_timer *next, long late) {
    struct sigevent event = next->event;
    long missed = next->interval ? late / next->interval : 0;
    int queued = event.sigev_notify == SIGEV_SIGNAL ?
        yarix_timer_queue(next->owner,event.sigev_signo) : 0;
    long extra = queued == 2 ? (long)next->overrun + 1 : 0;
    next->overrun = missed >= INT32_MAX-extra ? INT32_MAX : missed+extra;
    if (next->interval && missed < (INT64_MAX-next->deadline)/next->interval)
        next->deadline += (missed+1)*next->interval;
    else next->deadline = 0;
    return queued;
}

// The sleeper may wake before the timer worker at a shared deadline.
// Account for elapsed periods while the old mask is still in effect.
// A signal handler interrupting a timer operation must not lock recursively.
void yarix_timer_before_unblock(uintptr_t owner, uint32_t bits) {
    if (!bits || pthread_mutex_trylock(&timer_lock)) return;
    for (int i = 0; i < TIMER_COUNT; i++) {
        struct native_timer *t = &timers[i];
        if (t->owner != owner || !t->deadline || t->event.sigev_notify != SIGEV_SIGNAL ||
            !(bits & (1u << t->event.sigev_signo))) continue;
        long now = timer_now(t->clock);
        if (now >= t->deadline) timer_expire(t, now - t->deadline);
    }
    pthread_mutex_unlock(&timer_lock);
}

static void *timer_worker(void *unused) {
    (void)unused;
    for (;;) {
        pthread_mutex_lock(&timer_lock);
        struct native_timer *next = NULL;
        long shortest = INT64_MAX;
        for (int i = 0; i < TIMER_COUNT; i++) {
            struct native_timer *t = &timers[i];
            if (!t->deadline) continue;
            long now = timer_now(t->clock);
            if (now < 0) { t->deadline = 0; continue; }
            long remaining = t->deadline - now;
            if (!next || remaining < shortest) { shortest = remaining; next = t; }
        }
        if (!next) {
            timer_running = 0;
            pthread_mutex_unlock(&timer_lock);
            return NULL;
        }
        if (shortest > 0) {
            uint32_t seq = __atomic_load_n(&timer_sequence,__ATOMIC_ACQUIRE);
            int clock = next->clock;
            struct timespec deadline = from_ns(next->deadline);
            pthread_mutex_unlock(&timer_lock);
            yarix_timed_wait_word(&timer_sequence,seq,clock,deadline.tv_sec,deadline.tv_nsec);
            continue;
        }
        struct sigevent event = next->event;
        pthread_t owner = next->thread;
        int queued = timer_expire(next, -shortest);
        pthread_mutex_unlock(&timer_lock);
        if (!queued && event.sigev_notify == SIGEV_SIGNAL) {
            if (pthread_kill(owner,event.sigev_signo)==ESRCH) raise(event.sigev_signo);
        } else if (!queued) timer_dispatch(event);
    }
}
static pthread_once_t timer_hooks;
static int timer_hook_error;
static void timer_child(void) {
    timer_lock = (pthread_mutex_t)PTHREAD_MUTEX_INITIALIZER;
    timer_running = 0;
    timer_sequence = 0;
    memset(timers,0,sizeof timers);
}
static void install_timer_hooks(void) {
    timer_hook_error = pthread_atfork(NULL,NULL,timer_child);
}
int timer_create(clockid_t clock, struct sigevent *ev, timer_t *out) {
    if (!out || (clock != CLOCK_REALTIME && clock != CLOCK_MONOTONIC)) return time_error(EINVAL);
    struct sigevent event = {.sigev_notify=SIGEV_SIGNAL,.sigev_signo=SIGALRM};
    if (ev) event = *ev;
    if (event.sigev_notify == SIGEV_THREAD) {
        if (!event.sigev_notify_function) return time_error(EINVAL);
        if (event.sigev_notify_attributes) return time_error(ENOTSUP);
    } else if (event.sigev_notify != SIGEV_NONE && (event.sigev_notify != SIGEV_SIGNAL ||
        sigismember(&(sigset_t){0},event.sigev_signo) < 0)) return time_error(EINVAL);
    if (timer_now(clock) < 0) return -1;
    pthread_once(&timer_hooks,install_timer_hooks);
    if (timer_hook_error) return time_error(timer_hook_error);
    pthread_mutex_lock(&timer_lock);
    for (int i = 0; i < TIMER_COUNT; i++) {
        if (timers[i].id) continue;
        timer_generation = timer_generation % (INT32_MAX/TIMER_COUNT-1) + 1;
        *out = timer_generation*TIMER_COUNT+i;
        timers[i] = (struct native_timer){.id=*out,.clock=clock,.event=event,.owner=(uintptr_t)__yarix_errno(),.thread=pthread_self()};
        pthread_mutex_unlock(&timer_lock);
        return 0;
    }
    pthread_mutex_unlock(&timer_lock);
    return time_error(EAGAIN);
}
static struct native_timer *lock_timer(timer_t id) {
    pthread_mutex_lock(&timer_lock);
    if (id > 0 && timers[id%TIMER_COUNT].id == id) return &timers[id%TIMER_COUNT];
    pthread_mutex_unlock(&timer_lock);
    errno = EINVAL;
    return NULL;
}
int timer_delete(timer_t id) {
    struct native_timer *t = lock_timer(id);
    if (!t) return -1;
    *t = (struct native_timer){0};
    timer_changed();
    pthread_mutex_unlock(&timer_lock);
    return 0;
}
int timer_getoverrun(timer_t id) {
    struct native_timer *t = lock_timer(id);
    if (!t) return -1;
    int result = t->overrun;
    pthread_mutex_unlock(&timer_lock);
    return result;
}
static void timer_snapshot(struct native_timer *t, struct itimerspec *out) {
    long left = t->deadline - timer_now(t->clock);
    out->it_value = from_ns(left > 0 ? left : 0);
    out->it_interval = from_ns(t->interval);
}
int timer_gettime(timer_t id, struct itimerspec *out) {
    if (!out) return time_error(EINVAL);
    struct native_timer *t = lock_timer(id);
    if (!t) return -1;
    timer_snapshot(t,out);
    pthread_mutex_unlock(&timer_lock);
    return 0;
}
int timer_settime(timer_t id, int flags, const struct itimerspec *in, struct itimerspec *old) {
    if (!in || flags & ~TIMER_ABSTIME) return time_error(EINVAL);
    long value = to_ns(in->it_value), interval = to_ns(in->it_interval);
    if (value < 0 || interval < 0) return time_error(EINVAL);
    struct native_timer *t = lock_timer(id);
    if (!t) return -1;
    if (value && !flags) {
        long now = timer_now(t->clock);
        if (now < 0 || value > INT64_MAX-now) {
            pthread_mutex_unlock(&timer_lock);
            return time_error(EOVERFLOW);
        }
        value += now;
    }
    if (value && !timer_running) {
        pthread_t worker;
        pthread_attr_t attr = {.detached=PTHREAD_CREATE_DETACHED};
        int rc = pthread_create(&worker,&attr,timer_worker,NULL);
        if (rc) { pthread_mutex_unlock(&timer_lock); return time_error(rc); }
        timer_running = 1;
    }
    if (old) timer_snapshot(t,old);
    t->deadline = value;
    t->interval = interval;
    t->overrun = 0;
    timer_changed();
    pthread_mutex_unlock(&timer_lock);
    return 0;
}

int sched_rr_get_interval(pid_t pid,struct timespec *out) {
    if (!out) return time_error(EINVAL);
    if (sched_mode(pid)<0) return -1;
    *out=(struct timespec){0,10000000};
    return 0;
}

static int change_mask(int sig,int how,sigset_t *old) {
    sigset_t set=0;
    if (sig==SIGSTOP || sig==SIGKILL) return time_error(EINVAL);
    if (sigaddset(&set,sig)) return -1;
    return sigprocmask(how,&set,old);
}
int sighold(int sig) { return change_mask(sig,SIG_BLOCK,NULL); }
int sigrelse(int sig) { return change_mask(sig,SIG_UNBLOCK,NULL); }
int sigignore(int sig) { return signal(sig,SIG_IGN)==SIG_ERR ? -1 : 0; }
yarix_handler_t sigset(int sig,yarix_handler_t handler) {
    struct sigaction old;
    sigset_t blocked;
    if (sigaction(sig,NULL,&old)) return SIG_ERR;
    if (handler!=SIG_HOLD && signal(sig,handler)==SIG_ERR) return SIG_ERR;
    if (change_mask(sig,handler==SIG_HOLD ? SIG_BLOCK : SIG_UNBLOCK,&blocked)) return SIG_ERR;
    return sigismember(&blocked,sig) ? SIG_HOLD : old.sa_handler;
}
int sigpause(int sig) {
    sigset_t set;
    if (sigprocmask(SIG_BLOCK,NULL,&set) || sigdelset(&set,sig)) return -1;
    return sigsuspend(&set);
}
