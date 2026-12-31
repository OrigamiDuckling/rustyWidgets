// Keep longjmp inside Lua/C. All scripts are text-only and run under a protected call.
#include <stdlib.h>
#include <stdio.h>
#include "lua.h"
#include "lauxlib.h"
#include "lualib.h"
typedef struct { size_t used; lua_State *L; } Script;
static void *budget(void *data,void *p,size_t old,size_t n){
 Script *s=data;
 if(!p) old=0;
 if(n==0){free(p);s->used-=old;return NULL;}
 if(n>4194304 || s->used-old+n>4194304) return NULL;
 void *q=realloc(p,n);
 if(q)s->used=s->used-old+n;
 return q;
}
static void stop(lua_State *L,lua_Debug *ar){luaL_error(L,"instruction limit");}
Script *script_new(void){
 Script *s=calloc(1,sizeof(Script));
 if(!s)return NULL;
 lua_State *L=s->L=lua_newstate(budget,s);
 if(!L){free(s);return NULL;}
 luaL_requiref(L,"_G",luaopen_base,1);
 luaL_requiref(L,"math",luaopen_math,1);
 luaL_requiref(L,"string",luaopen_string,1);
 luaL_requiref(L,"utf8",luaopen_utf8,1);
 luaL_requiref(L,"table",luaopen_table,1);
 lua_settop(L,0);
 return s;
}
int run_chunk(Script *s,const char *src,size_t len,char *out,size_t cap){
 lua_State *L=s->L;
 lua_sethook(L,stop,LUA_MASKCOUNT,150000);
 int err=luaL_loadbufferx(L,src,len,"skin","t");
 if(!err)err=lua_pcall(L,0,1,0);
 const char *res=lua_type(L,-1)==LUA_TSTRING?lua_tostring(L,-1):NULL;
 if(res)snprintf(out,cap,"%s",res);
 else if(lua_isnumber(L,-1))snprintf(out,cap,"%.14g",lua_tonumber(L,-1));
 else snprintf(out,cap,"%s",err?"Lua failure":"");
 lua_settop(L,0);
 return err;
}
void script_free(Script *s){lua_close(s->L);free(s);}
