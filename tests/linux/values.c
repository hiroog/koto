// The C side of values.k
#include <stdint.h>
// An enum of koto is a union of structs that all begin with the tag. The second 8 bytes of Real are for floats in both.
typedef union{uint8_t tag;struct{uint8_t tag;double d;}one;struct{uint8_t tag;float f[3];}three;} Real;
typedef union{uint8_t tag;struct{uint8_t tag;float f;}f;struct{uint8_t tag;int32_t i;}i;} Either;
typedef struct{int32_t x;Real r;} Large;
typedef struct{} Empty;
typedef struct{Empty e;double x;} Around;
typedef struct{uint8_t*p;uint64_t n;} Text;
typedef struct{int32_t x,y;} Point;
Real real(int k,Real a,double x){
    Real one={.one={0,2.25}},three={.three={1,{3.5f,4.5f,5.5f}}};
    if(k==1)return a.tag==1&&a.three.f[0]==1.5f&&a.three.f[1]==2.5f&&a.three.f[2]==-1.5f&&x==0.5?one:three;
    return a.tag==0&&a.one.d==1e300&&x==0.5?three:one;
}
Either either(Either a,int x){
    if(x==7)return a.tag==1&&a.i.i==-5?(Either){.f={0,0.75f}}:(Either){.i={1,0}};
    return a.tag==0&&a.f.f==2.5f?(Either){.i={1,x}}:(Either){.f={0,0}};
}
Large large(Large a){a.x++;a.r.one.d*=2;return a;}
Around around(Empty a,int x,Around b,Empty c,int y){b.x+=x*10+y;return b;}
Empty nothing(int*p){*p=5;return(Empty){};}
Text rest(Text t){return(Text){t.p+1,t.n-1};}
long long both(Point p){return p.x*100+p.y;}
double sum(int n,Point p,double x,Point*q){for(int i=0;i<n;i++)x+=q[i].x*p.x+q[i].y*p.y;return x;}
