#pragma once
#include <string>
#include <vector>
#include <utility>
#include <cstdlib>
#include <cstdio>

// Minimal JSON value for the control pipe and the MCP server. UTF-8 in, UTF-8 out.
struct Json {
    enum Type { Null, Bool, Number, String, Array, Object } type=Null;
    bool b=false;
    double n=0;
    std::string s;
    std::vector<Json> a;
    std::vector<std::pair<std::string,Json>> o;

    static Json str(std::string v){Json j;j.type=String;j.s=std::move(v);return j;}
    static Json num(double v){Json j;j.type=Number;j.n=v;return j;}
    static Json boolean(bool v){Json j;j.type=Bool;j.b=v;return j;}
    static Json array(){Json j;j.type=Array;return j;}
    static Json object(){Json j;j.type=Object;return j;}

    const Json& operator[](std::string_view key)const{
        static const Json none;
        if(type==Object)for(auto& [k,v]:o)if(k==key)return v;
        return none;
    }
    Json& set(std::string key,Json v){type=Object;o.emplace_back(std::move(key),std::move(v));return *this;}
    Json& push(Json v){type=Array;a.push_back(std::move(v));return *this;}
    bool has(std::string_view key)const{return (*this)[key].type!=Null;}
    std::string text(std::string fallback={})const{return type==String?s:fallback;}
    double number(double fallback=0)const{return type==Number?n:fallback;}
    bool flag(bool fallback=false)const{return type==Bool?b:fallback;}

    static void quote(std::string& out,const std::string& v){
        out+='"';
        for(unsigned char c:v){
            switch(c){
                case '"':out+="\\\"";break;
                case '\\':out+="\\\\";break;
                case '\n':out+="\\n";break;
                case '\r':out+="\\r";break;
                case '\t':out+="\\t";break;
                default:
                    if(c<0x20){char buf[8];snprintf(buf,sizeof(buf),"\\u%04x",c);out+=buf;}
                    else out+=char(c);
            }
        }
        out+='"';
    }
    void dump(std::string& out)const{
        switch(type){
            case Null:out+="null";break;
            case Bool:out+=b?"true":"false";break;
            case Number:{
                char buf[32];
                if(n==double(long long(n)))snprintf(buf,sizeof(buf),"%lld",long long(n));
                else snprintf(buf,sizeof(buf),"%.17g",n);
                out+=buf;break;
            }
            case String:quote(out,s);break;
            case Array:
                out+='[';
                for(size_t i=0;i<a.size();i++){if(i)out+=',';a[i].dump(out);}
                out+=']';break;
            case Object:
                out+='{';
                for(size_t i=0;i<o.size();i++){if(i)out+=',';quote(out,o[i].first);out+=':';o[i].second.dump(out);}
                out+='}';break;
        }
    }
    std::string dump()const{std::string out;dump(out);return out;}

    // Returns false on malformed input.
    static bool parse(std::string_view text,Json& out){
        size_t i=0;
        if(!value(text,i,out,0))return false;
        space(text,i);
        return i==text.size();
    }
private:
    static void space(std::string_view t,size_t& i){while(i<t.size() && (t[i]==' '||t[i]=='\t'||t[i]=='\n'||t[i]=='\r'))++i;}
    static void utf8(std::string& out,unsigned cp){
        if(cp<0x80)out+=char(cp);
        else if(cp<0x800){out+=char(0xC0|cp>>6);out+=char(0x80|(cp&63));}
        else if(cp<0x10000){out+=char(0xE0|cp>>12);out+=char(0x80|(cp>>6&63));out+=char(0x80|(cp&63));}
        else{out+=char(0xF0|cp>>18);out+=char(0x80|(cp>>12&63));out+=char(0x80|(cp>>6&63));out+=char(0x80|(cp&63));}
    }
    static bool hex4(std::string_view t,size_t i,unsigned& v){
        if(i+4>t.size())return false;
        v=0;
        for(size_t k=i;k<i+4;k++){
            char c=t[k];v<<=4;
            if(c>='0'&&c<='9')v|=c-'0';
            else if(c>='a'&&c<='f')v|=c-'a'+10;
            else if(c>='A'&&c<='F')v|=c-'A'+10;
            else return false;
        }
        return true;
    }
    static bool string(std::string_view t,size_t& i,std::string& out){
        if(i>=t.size()||t[i]!='"')return false;
        ++i;
        while(i<t.size()){
            char c=t[i++];
            if(c=='"')return true;
            if(c!='\\'){out+=c;continue;}
            if(i>=t.size())return false;
            char e=t[i++];
            switch(e){
                case '"':out+='"';break;
                case '\\':out+='\\';break;
                case '/':out+='/';break;
                case 'b':out+='\b';break;
                case 'f':out+='\f';break;
                case 'n':out+='\n';break;
                case 'r':out+='\r';break;
                case 't':out+='\t';break;
                case 'u':{
                    unsigned cp;
                    if(!hex4(t,i,cp))return false;
                    i+=4;
                    if(cp>=0xD800 && cp<0xDC00 && i+6<=t.size() && t[i]=='\\' && t[i+1]=='u'){
                        unsigned lo;
                        if(hex4(t,i+2,lo) && lo>=0xDC00 && lo<0xE000){cp=0x10000+((cp-0xD800)<<10)+(lo-0xDC00);i+=6;}
                    }
                    utf8(out,cp);break;
                }
                default:return false;
            }
        }
        return false;
    }
    static bool value(std::string_view t,size_t& i,Json& out,int depth){
        if(depth>64)return false;
        space(t,i);
        if(i>=t.size())return false;
        char c=t[i];
        if(c=='{'){
            out=object();++i;space(t,i);
            if(i<t.size()&&t[i]=='}'){++i;return true;}
            for(;;){
                std::string key;Json v;
                space(t,i);
                if(!string(t,i,key))return false;
                space(t,i);
                if(i>=t.size()||t[i]!=':')return false;
                ++i;
                if(!value(t,i,v,depth+1))return false;
                out.o.emplace_back(std::move(key),std::move(v));
                space(t,i);
                if(i<t.size()&&t[i]==','){++i;continue;}
                if(i<t.size()&&t[i]=='}'){++i;return true;}
                return false;
            }
        }
        if(c=='['){
            out=array();++i;space(t,i);
            if(i<t.size()&&t[i]==']'){++i;return true;}
            for(;;){
                Json v;
                if(!value(t,i,v,depth+1))return false;
                out.a.push_back(std::move(v));
                space(t,i);
                if(i<t.size()&&t[i]==','){++i;continue;}
                if(i<t.size()&&t[i]==']'){++i;return true;}
                return false;
            }
        }
        if(c=='"'){out.type=String;return string(t,i,out.s);}
        auto word=[&](std::string_view w){if(t.substr(i,w.size())!=w)return false;i+=w.size();return true;};
        if(word("true")){out=boolean(true);return true;}
        if(word("false")){out=boolean(false);return true;}
        if(word("null")){out=Json();return true;}
        std::string num;
        while(i<t.size() && (isdigit((unsigned char)t[i])||t[i]=='-'||t[i]=='+'||t[i]=='.'||t[i]=='e'||t[i]=='E'))num+=t[i++];
        if(num.empty())return false;
        char* end=nullptr;
        out=Json::num(strtod(num.c_str(),&end));
        return end && !*end;
    }
};
