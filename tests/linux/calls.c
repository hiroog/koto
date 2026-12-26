// The C side of calls.k
#include <stdint.h>
#include <stdbool.h>
long many(int8_t a,uint8_t b,int16_t c,uint16_t d,int32_t e,uint32_t f,int64_t g,int8_t h,uint16_t i,float x,double y,int j){return a==-1&&b==200&&c==-300&&d==60000&&e==-5&&f==4000000000u&&g==-7&&h==-8&&i==65535&&x==1.5f&&y==-2.5&&j==-9;}
double floats(float a,double b,float c,double d,float e,double f,float g,double h,float i,double j){return a*a+b*b+c*c+d*d+e*e+f*f+g*g+h*h+i*i+j*j;}
int8_t neg8(int x){return x;} uint8_t big8(int x){return x;} float half(float x){return x/2;} bool is_odd(int x){return x&1;}
uint8_t color(uint8_t c){return c==1?250:0;}
struct P{int a;double b;}; void fill(struct P*p,int n){for(int i=0;i<n;i++)p[i]=(struct P){i,i+0.5};}
int call_back(int16_t(*f)(int8_t,uint8_t,int16_t,int,int64_t,uint32_t,int,int8_t,float,double)){return f(-1,255,-300,-5,-6,4000000000u,-7,-8,1.5f,2.5);}
static int add(int a,int b){return a+b;} int(*get_adder(void))(int,int){return add;}
