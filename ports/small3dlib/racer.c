/* Vibe Racer: steer through the illuminated gates. */
#define S3L_RESOLUTION_X 960
#define S3L_RESOLUTION_Y 600
#define S3L_PIXEL_FUNCTION shade
#include <yarix/retro3d.h>

static const S3L_Unit vertices[] = { S3L_CUBE_VERTICES(512) };
static const S3L_Index faces[] = { S3L_CUBE_TRIANGLES };
static S3L_Model3D models[128];
static uint32_t paint[128];
static S3L_Scene scene;
static int steer_left, steer_right, boost, car, travel, score, flash;
static unsigned checkpoint, distance;

static inline void shade(S3L_PixelInfo *p) {
    uint32_t c = paint[p->modelIndex];
    unsigned face = p->triangleIndex/2;
    if (face != 4) c = (c & 0xfefefe) >> 1 | (c & 0x808080);
    if (face == 1 || face == 3) c = (c & 0xfefefe) >> 1;
    retro_pixels[p->y][p->x] = 0xff000000 | c;
}

static void box(int x,int y,int z,int w,int h,int d,uint32_t color) {
    int i = scene.modelCount++;
    paint[i] = color;
    S3L_Transform3D *t = &models[i].transform;
    t->translation = (S3L_Vec4){x,y,z,0};
    t->scale = (S3L_Vec4){w,h,d,0};
}

static void input(YarixEvent e) {
    if (e.kind == YARIX_FOCUS && !e.a) steer_left = steer_right = boost = 0;
    if (e.kind != YARIX_KEY) return;
    switch (e.a) {
        case 0x1000012: case 'a': steer_left = !!e.b; break;
        case 0x1000014: case 'd': steer_right = !!e.b; break;
        case 0x1000013: case 'w': boost = !!e.b; break;
        case ' ': if (e.b == 1) retro_paused = !retro_paused; break;
        case 'r':
            if (e.b == 1) car = travel = score = flash = checkpoint = distance = retro_paused = 0;
            break;
    }
}

static int lane(unsigned n) {
    static const int lanes[] = {0,850,-850,0,-850,850,850,0};
    return lanes[n%8];
}

static void sky(void) {
    for (int y=0; y<S3L_RESOLUTION_Y; ++y) {
        int row = y/3;
        uint32_t c = row < 100 ? 0x160e42 + row*0x020001 : 0x251840;
        for (int x=0; x<S3L_RESOLUTION_X; ++x) {
            int dx=x-480, dy=y-234;
            uint32_t v = c;
            if (dx*dx+dy*dy < 114*114 && (row<65 || row%6>1))
                v = 0xffdb74 - (row-40)*0x000200;
            else if (row<60 && (x*127+y*313)%5737==0) v=0xffdbee;
            retro_pixels[y][x] = 0xff000000 | v;
        }
    }
}

static void digit(int x, int n) {
    static const unsigned glyph[] = {075557,026227,071747,071717,055711,
                                     074717,074757,071111,075757,075717};
    for (int i=0;i<15;i++) if (glyph[n] & (1u << (14-i)))
        for (int j=0;j<36;j++)
            retro_pixels[30+i/3*6+j/6][x*3+i%3*6+j%6] = 0xffffffff;
}

static void frame(unsigned ms) {
    if (!retro_paused) {
        car += (steer_right-steer_left)*(int)ms*3;
        if (car>1430) car=1430;
        if (car< -1430) car=-1430;
        travel += ms*(boost ? 8 : 4);
        distance = (distance + ms*(boost ? 8 : 4)) % (1800*12);
        if (flash>0) flash -= (int)ms;
        if (travel>=8192) {
            int error=car-lane(checkpoint++);
            if (error>-480 && error<480) score=(score+1)%1000;
            else { score=0; flash=300; }
            travel-=8192;
        }
    }
    sky();
    scene.modelCount=0;
    scene.camera.transform.translation.x = car/3;
    box(0,-840,11000,3400,100,21800,0x302548);
    for (int side=-1;side<=1;side+=2) {
        box(side*1660,-780,11000,64,30,21800,0xff418c);
        for (int i=0;i<12;i++) {
            int z=1500+1800*i-(int)(distance%1800);
            if (z<650) continue;
            int h=1250+(((i+(int)distance/1800)%12)*739+side*508+1000)%2600;
            box(side*3000,h/2-860,z,1460,h,1200,0x463474);
            box(side*2250,h/2-860,z,36,h,50,0xb763ff);
            box(side*560,-780,z,40,20,790,0x9284cf);
        }
    }
    for (int i=0;i<3;i++) {
        int z=10240+i*8192-travel, x=lane(checkpoint+i);
        if (z>21900) continue;
        for (int side=-1;side<=1;side+=2)
            box(x+side*700,-170,z,78,1280,130,0x28ffe8);
        box(x,480,z,1480,100,140,0x28ffe8);
    }
    box(car,-615,2048,690,150,690,flash>0 ? 0xff413c : 0xffad23);
    box(car,-488,2050,430,120,370,0x3387b9);
    box(car,-495,1760,780,44,72,0xffdf65);
    for (int side=-1;side<=1;side+=2) {
        box(car+side*247,-609,1690,152,54,30,0xff2549);
        box(car+side*330,-690,2048,105,193,624,0x14102a);
    }
    S3L_drawScene(scene);
    digit(10,score/100); digit(18,score/10%10); digit(26,score%10);
    if (retro_paused)
        for (int y=264;y<336;y++) for (int x=453;x<507;x++)
            if (x<471 || x>=489) retro_pixels[y][x]=0xffffffff;
}

int main(void) {
    for (unsigned i=0;i<128;i++) S3L_model3DInit(vertices,8,faces,12,&models[i]);
    S3L_sceneInit(models,0,&scene);
    return retro_run("Vibe Racer   A/D Steer   W Boost   Space Pause   R Reset",frame,input);
}
